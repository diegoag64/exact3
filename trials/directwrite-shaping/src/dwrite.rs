//! Live Windows DirectWrite shaper for `LLP 1172.004` step 16.
//!
//! Exercises `IDWriteFactory5`, `IDWriteInMemoryFontFileLoader`,
//! `IDWriteFontFallback`, `IDWriteFontFace5` explicit variation-axis
//! instancing (`opsz`, `wght`), and `IDWriteTextAnalyzer` (`AnalyzeScript`,
//! `AnalyzeBidi`, `AnalyzeLineBreakpoints`, `GetGlyphs`, `GetGlyphPlacements`)
//! without creating any window, swap chain, or GPU device.
#![allow(unsafe_code)]

use crate::contract::{
    clusters_from_dwrite, utf16_to_utf8_table, ShapeRequest, ShapedGlyph, ShapedParagraph,
    ShapedRun, Shaper, ShaperFacts, TextDirection,
};
use std::cell::RefCell;
use windows::{
    core::{s, w, Interface, OutRef, Ref, Result as WinResult, GUID, HRESULT, PCWSTR},
    Win32::{
        Foundation::{FreeLibrary, HMODULE},
        Graphics::DirectWrite::*,
        System::LibraryLoader::{GetProcAddress, LoadLibraryW},
    },
};

const E_NOT_SUFFICIENT_BUFFER: HRESULT = HRESULT(0x8007_007A_u32 as i32);

struct DWriteLibrary(HMODULE);

impl Drop for DWriteLibrary {
    fn drop(&mut self) {
        unsafe {
            let _ = FreeLibrary(self.0);
        }
    }
}

#[windows_core::implement(IDWriteTextAnalysisSource)]
struct AnalysisSource {
    utf16: Vec<u16>,
    locale_utf16: Vec<u16>,
    reading_direction: DWRITE_READING_DIRECTION,
}

impl AnalysisSource {
    fn new(text: &str, locale: &str, direction: TextDirection) -> Self {
        let utf16 = text.encode_utf16().collect();
        let mut locale_utf16: Vec<u16> = locale.encode_utf16().collect();
        locale_utf16.push(0);
        let reading_direction = match direction {
            TextDirection::Ltr => DWRITE_READING_DIRECTION_LEFT_TO_RIGHT,
            TextDirection::Rtl => DWRITE_READING_DIRECTION_RIGHT_TO_LEFT,
        };
        Self {
            utf16,
            locale_utf16,
            reading_direction,
        }
    }
}

impl IDWriteTextAnalysisSource_Impl for AnalysisSource_Impl {
    fn GetTextAtPosition(
        &self,
        textposition: u32,
        textstring: *mut *mut u16,
        textlength: *mut u32,
    ) -> WinResult<()> {
        let pos = textposition as usize;
        unsafe {
            if pos >= self.utf16.len() {
                *textstring = std::ptr::null_mut();
                *textlength = 0;
            } else {
                *textstring = self.utf16.as_ptr().add(pos) as *mut u16;
                *textlength = (self.utf16.len() - pos) as u32;
            }
        }
        Ok(())
    }

    fn GetTextBeforePosition(
        &self,
        textposition: u32,
        textstring: *mut *mut u16,
        textlength: *mut u32,
    ) -> WinResult<()> {
        let pos = (textposition as usize).min(self.utf16.len());
        unsafe {
            if pos == 0 {
                *textstring = std::ptr::null_mut();
                *textlength = 0;
            } else {
                *textstring = self.utf16.as_ptr() as *mut u16;
                *textlength = pos as u32;
            }
        }
        Ok(())
    }

    fn GetParagraphReadingDirection(&self) -> DWRITE_READING_DIRECTION {
        self.reading_direction
    }

    fn GetLocaleName(
        &self,
        textposition: u32,
        textlength: *mut u32,
        localename: *mut *mut u16,
    ) -> WinResult<()> {
        let pos = (textposition as usize).min(self.utf16.len());
        unsafe {
            *textlength = (self.utf16.len() - pos) as u32;
            *localename = self.locale_utf16.as_ptr() as *mut u16;
        }
        Ok(())
    }

    fn GetNumberSubstitution(
        &self,
        textposition: u32,
        textlength: *mut u32,
        numbersubstitution: OutRef<IDWriteNumberSubstitution>,
    ) -> WinResult<()> {
        let pos = (textposition as usize).min(self.utf16.len());
        unsafe {
            *textlength = (self.utf16.len() - pos) as u32;
        }
        let _ = numbersubstitution.write(None);
        Ok(())
    }
}

#[derive(Clone, Copy)]
struct ScriptRun {
    start: u32,
    len: u32,
    analysis: DWRITE_SCRIPT_ANALYSIS,
}

#[derive(Clone, Copy)]
struct BidiRun {
    start: u32,
    len: u32,
    resolved: u8,
}

#[windows_core::implement(IDWriteTextAnalysisSink)]
struct AnalysisSink {
    scripts: RefCell<Vec<ScriptRun>>,
    bidi: RefCell<Vec<BidiRun>>,
    breakpoints: RefCell<Vec<DWRITE_LINE_BREAKPOINT>>,
}

impl AnalysisSink {
    fn new(utf16_len: usize) -> Self {
        Self {
            scripts: RefCell::new(Vec::new()),
            bidi: RefCell::new(Vec::new()),
            breakpoints: RefCell::new(vec![DWRITE_LINE_BREAKPOINT::default(); utf16_len]),
        }
    }
}

impl IDWriteTextAnalysisSink_Impl for AnalysisSink_Impl {
    fn SetScriptAnalysis(
        &self,
        textposition: u32,
        textlength: u32,
        scriptanalysis: *const DWRITE_SCRIPT_ANALYSIS,
    ) -> WinResult<()> {
        if let Some(analysis) = unsafe { scriptanalysis.as_ref().copied() } {
            self.scripts.borrow_mut().push(ScriptRun {
                start: textposition,
                len: textlength,
                analysis,
            });
        }
        Ok(())
    }

    fn SetLineBreakpoints(
        &self,
        textposition: u32,
        textlength: u32,
        linebreakpoints: *const DWRITE_LINE_BREAKPOINT,
    ) -> WinResult<()> {
        if !linebreakpoints.is_null() {
            let src = unsafe { std::slice::from_raw_parts(linebreakpoints, textlength as usize) };
            let mut dst = self.breakpoints.borrow_mut();
            let start = textposition as usize;
            let end = (start + src.len()).min(dst.len());
            dst[start..end].copy_from_slice(&src[..end - start]);
        }
        Ok(())
    }

    fn SetBidiLevel(
        &self,
        textposition: u32,
        textlength: u32,
        _explicitlevel: u8,
        resolvedlevel: u8,
    ) -> WinResult<()> {
        self.bidi.borrow_mut().push(BidiRun {
            start: textposition,
            len: textlength,
            resolved: resolvedlevel,
        });
        Ok(())
    }

    fn SetNumberSubstitution(
        &self,
        _textposition: u32,
        _textlength: u32,
        _numbersubstitution: Ref<IDWriteNumberSubstitution>,
    ) -> WinResult<()> {
        Ok(())
    }
}

/// Live DirectWrite shaper backed by `IDWriteFactory5` and `IDWriteTextAnalyzer`.
pub struct DirectWriteShaper {
    factory: IDWriteFactory5,
    analyzer: IDWriteTextAnalyzer,
    system_collection: IDWriteFontCollection,
    fallback: IDWriteFontFallback,
    loader: IDWriteInMemoryFontFileLoader,
    in_memory_files: Vec<IDWriteFontFile>,
    _library: DWriteLibrary,
}

impl Drop for DirectWriteShaper {
    fn drop(&mut self) {
        self.in_memory_files.clear();
        unsafe {
            let _ = self.factory.UnregisterFontFileLoader(&self.loader);
        }
    }
}

impl DirectWriteShaper {
    /// Open an isolated `IDWriteFactory5` and initialize system fallback +
    /// in-memory font file loading.
    pub fn new() -> Result<Self, String> {
        unsafe {
            let module = LoadLibraryW(w!("dwrite.dll"))
                .map_err(|e| format!("LoadLibraryW(dwrite.dll): {e}"))?;
            let library = DWriteLibrary(module);
            let proc = GetProcAddress(module, s!("DWriteCreateFactory"))
                .ok_or_else(|| "DWriteCreateFactory export missing".to_string())?;
            type CreateFn = unsafe extern "system" fn(
                DWRITE_FACTORY_TYPE,
                *const GUID,
                *mut *mut std::ffi::c_void,
            ) -> HRESULT;
            let create: CreateFn = std::mem::transmute(proc);
            let mut raw = std::ptr::null_mut();
            create(
                DWRITE_FACTORY_TYPE_ISOLATED,
                &IDWriteFactory5::IID,
                &mut raw,
            )
            .ok()
            .map_err(|e| format!("DWriteCreateFactory(IDWriteFactory5): {e}"))?;
            let factory = IDWriteFactory5::from_raw(raw);
            let analyzer = factory
                .CreateTextAnalyzer()
                .map_err(|e| format!("CreateTextAnalyzer: {e}"))?;
            let system_collection = if let Ok(factory6) = factory.cast::<IDWriteFactory6>() {
                // Typographic family model exposes variable families such as "Segoe UI Variable"
                // directly so IDWriteFontFace5::HasVariations and explicit opsz/wght axes apply.
                factory6
                    .GetSystemFontCollection(false, DWRITE_FONT_FAMILY_MODEL_TYPOGRAPHIC)
                    .map_err(|e| format!("IDWriteFactory6::GetSystemFontCollection: {e}"))?
                    .cast::<IDWriteFontCollection>()
                    .map_err(|e| format!("cast IDWriteFontCollection: {e}"))?
            } else {
                let base: IDWriteFactory = factory
                    .cast()
                    .map_err(|e| format!("cast IDWriteFactory: {e}"))?;
                let mut collection = None;
                base.GetSystemFontCollection(&mut collection, false)
                    .map_err(|e| format!("GetSystemFontCollection: {e}"))?;
                collection.ok_or_else(|| "system font collection unavailable".to_string())?
            };
            let factory2: IDWriteFactory2 = factory
                .cast()
                .map_err(|e| format!("cast IDWriteFactory2: {e}"))?;
            let fallback = factory2
                .GetSystemFontFallback()
                .map_err(|e| format!("GetSystemFontFallback: {e}"))?;
            let loader = factory
                .CreateInMemoryFontFileLoader()
                .map_err(|e| format!("CreateInMemoryFontFileLoader: {e}"))?;
            factory
                .RegisterFontFileLoader(&loader)
                .map_err(|e| format!("RegisterFontFileLoader: {e}"))?;
            Ok(Self {
                factory,
                analyzer,
                system_collection,
                fallback,
                loader,
                in_memory_files: Vec::new(),
                _library: library,
            })
        }
    }

    fn font_family_name(font: &IDWriteFont) -> String {
        unsafe {
            let Ok(family) = font.GetFontFamily() else {
                return "<unknown>".into();
            };
            let Ok(names) = family.GetFamilyNames() else {
                return "<unknown>".into();
            };
            let mut idx = 0u32;
            let mut exists = windows_core::BOOL(0);
            let _ = names.FindLocaleName(w!("en-us"), &mut idx, &mut exists);
            if !exists.as_bool() {
                idx = 0;
            }
            let Ok(len) = names.GetStringLength(idx) else {
                return "<unknown>".into();
            };
            let mut buf = vec![0u16; len as usize + 1];
            if names.GetString(idx, &mut buf).is_err() {
                return "<unknown>".into();
            }
            String::from_utf16_lossy(&buf[..len as usize])
        }
    }

    fn apply_explicit_variations(
        face: IDWriteFontFace,
        request: &ShapeRequest,
    ) -> (IDWriteFontFace, bool, Vec<(String, f32)>) {
        unsafe {
            let Ok(face5) = face.cast::<IDWriteFontFace5>() else {
                return (face, false, Vec::new());
            };
            if !face5.HasVariations().as_bool() {
                return (face, false, Vec::new());
            }
            let Ok(resource) = face5.GetFontResource() else {
                return (face, true, Vec::new());
            };
            let axis_count = resource.GetFontAxisCount() as usize;
            if axis_count == 0 {
                return (face, true, Vec::new());
            }
            let mut defaults = vec![DWRITE_FONT_AXIS_VALUE::default(); axis_count];
            let mut ranges = vec![DWRITE_FONT_AXIS_RANGE::default(); axis_count];
            if resource.GetDefaultFontAxisValues(&mut defaults).is_err()
                || resource.GetFontAxisRanges(&mut ranges).is_err()
            {
                return (face, true, Vec::new());
            }
            let mut applied = Vec::new();
            for (val, range) in defaults.iter_mut().zip(ranges.iter()) {
                if val.axisTag == DWRITE_FONT_AXIS_TAG_OPTICAL_SIZE {
                    val.value = request
                        .resolved_opsz()
                        .clamp(range.minValue, range.maxValue);
                    applied.push(("opsz".into(), val.value));
                } else if val.axisTag == DWRITE_FONT_AXIS_TAG_WEIGHT {
                    val.value = request.weight.clamp(range.minValue, range.maxValue);
                    applied.push(("wght".into(), val.value));
                }
            }
            let Ok(instanced) = resource.CreateFontFace(DWRITE_FONT_SIMULATIONS_NONE, &defaults)
            else {
                return (face, true, applied);
            };
            match instanced.cast::<IDWriteFontFace>() {
                Ok(upgraded) => (upgraded, true, applied),
                Err(_) => (face, true, applied),
            }
        }
    }
}

impl Shaper for DirectWriteShaper {
    fn name(&self) -> &'static str {
        "directwrite"
    }

    fn facts(&self) -> ShaperFacts {
        ShaperFacts {
            clusters: true,
            glyph_to_source: true,
            fallback_font: true,
            intra_run_break_safety: true,
            cross_run_context: false,
            safe_to_concatenate: false,
            explicit_variation_axes: true,
        }
    }

    fn register_in_memory_font(&mut self, bytes: &[u8]) -> Result<bool, String> {
        let len: u32 = bytes
            .len()
            .try_into()
            .map_err(|_| "font file exceeds u32 length".to_string())?;
        unsafe {
            let file = self
                .loader
                .CreateInMemoryFontFileReference(&self.factory, bytes.as_ptr().cast(), len, None)
                .map_err(|e| format!("CreateInMemoryFontFileReference: {e}"))?;
            let mut supported = windows_core::BOOL(0);
            let mut file_type = DWRITE_FONT_FILE_TYPE::default();
            let mut face_type = DWRITE_FONT_FACE_TYPE::default();
            let mut face_count = 0u32;
            file.Analyze(
                &mut supported,
                &mut file_type,
                Some(&mut face_type),
                &mut face_count,
            )
            .map_err(|e| format!("IDWriteFontFile::Analyze: {e}"))?;
            if !supported.as_bool() || face_count == 0 {
                return Ok(false);
            }
            self.in_memory_files.push(file);
            Ok(true)
        }
    }

    fn shape_paragraph(
        &mut self,
        text: &str,
        request: &ShapeRequest,
    ) -> Result<ShapedParagraph, String> {
        let utf16: Vec<u16> = text.encode_utf16().collect();
        let utf16_table = utf16_to_utf8_table(text);
        if utf16.is_empty() {
            return Ok(ShapedParagraph {
                facts: self.facts(),
                runs: Vec::new(),
                platform_breaks: Some(Vec::new()),
            });
        }

        let source_impl = AnalysisSource::new(text, &request.locale, request.direction);
        let source: IDWriteTextAnalysisSource = source_impl.into();
        let sink_impl = AnalysisSink::new(utf16.len());
        let sink_com: IDWriteTextAnalysisSink = sink_impl.into();

        unsafe {
            self.analyzer
                .AnalyzeScript(&source, 0, utf16.len() as u32, &sink_com)
                .map_err(|e| format!("AnalyzeScript: {e}"))?;
            self.analyzer
                .AnalyzeBidi(&source, 0, utf16.len() as u32, &sink_com)
                .map_err(|e| format!("AnalyzeBidi: {e}"))?;
            self.analyzer
                .AnalyzeLineBreakpoints(&source, 0, utf16.len() as u32, &sink_com)
                .map_err(|e| format!("AnalyzeLineBreakpoints: {e}"))?;
        }

        let sink_ref: &AnalysisSink = unsafe { windows_core::AsImpl::as_impl(&sink_com) };
        let scripts = sink_ref.scripts.borrow().clone();
        let bidi = sink_ref.bidi.borrow().clone();
        let breakpoints = sink_ref.breakpoints.borrow().clone();

        // Collect DirectWrite's own break opportunities (can-break or must-break).
        let mut platform_breaks = Vec::new();
        for (i, bp) in breakpoints.iter().enumerate() {
            let before_cond = bp._bitfield & 0b11;
            if i > 0 && (before_cond == 1 || before_cond == 3) {
                let byte_pos = utf16_table[i];
                if platform_breaks.last().copied() != Some(byte_pos) {
                    platform_breaks.push(byte_pos);
                }
            }
        }

        // Resolve font fallback across the paragraph in UTF-16 order.
        let mut family_w: Vec<u16> = request.family.encode_utf16().collect();
        family_w.push(0);
        let mut locale_w: Vec<u16> = request.locale.encode_utf16().collect();
        locale_w.push(0);
        let weight = DWRITE_FONT_WEIGHT(request.weight.round() as i32);

        let mut font_runs: Vec<(u32, u32, Option<IDWriteFont>, f32)> = Vec::new();
        let mut pos = 0u32;
        while (pos as usize) < utf16.len() {
            let remaining = (utf16.len() as u32) - pos;
            let mut mapped_len = 0u32;
            let mut mapped_font: Option<IDWriteFont> = None;
            let mut scale = 1.0f32;
            unsafe {
                self.fallback
                    .MapCharacters(
                        &source,
                        pos,
                        remaining,
                        &self.system_collection,
                        PCWSTR(family_w.as_ptr()),
                        weight,
                        DWRITE_FONT_STYLE_NORMAL,
                        DWRITE_FONT_STRETCH_NORMAL,
                        &mut mapped_len,
                        &mut mapped_font,
                        &mut scale,
                    )
                    .map_err(|e| format!("MapCharacters at {pos}: {e}"))?;
            }
            let step = mapped_len.max(1).min(remaining);
            font_runs.push((pos, pos + step, mapped_font, scale));
            pos += step;
        }

        // Intersect script, bidi, and fallback runs into homogeneous shaping spans.
        let mut boundaries = vec![0u32, utf16.len() as u32];
        for s in &scripts {
            boundaries.push(s.start);
            boundaries.push(s.start + s.len);
        }
        for b in &bidi {
            boundaries.push(b.start);
            boundaries.push(b.start + b.len);
        }
        for (start, end, _, _) in &font_runs {
            boundaries.push(*start);
            boundaries.push(*end);
        }
        boundaries.sort_unstable();
        boundaries.dedup();

        let mut runs = Vec::new();
        for pair in boundaries.windows(2) {
            let (u_start, u_end) = (pair[0], pair[1]);
            if u_start == u_end {
                continue;
            }
            let script = scripts
                .iter()
                .find(|s| u_start >= s.start && u_start < s.start + s.len)
                .map(|s| s.analysis)
                .unwrap_or_default();
            let bidi_level = bidi
                .iter()
                .find(|b| u_start >= b.start && u_start < b.start + b.len)
                .map(|b| b.resolved)
                .unwrap_or(0);
            let is_rtl = bidi_level % 2 == 1;
            let font_entry = font_runs
                .iter()
                .find(|(s, e, _, _)| u_start >= *s && u_start < *e);
            let (font_opt, scale) = font_entry
                .map(|(_, _, f, sc)| (f.clone(), *sc))
                .unwrap_or((None, 1.0));
            let Some(font) = font_opt else {
                return Err(format!(
                    "DirectWrite fallback returned no font for UTF-16 range {u_start}..{u_end}"
                ));
            };

            let font_name = Self::font_family_name(&font);
            let raw_face = unsafe {
                font.CreateFontFace()
                    .map_err(|e| format!("CreateFontFace({font_name}): {e}"))?
            };
            let (face, has_variations, applied_axes) =
                Self::apply_explicit_variations(raw_face, request);

            let run_u16 = &utf16[u_start as usize..u_end as usize];
            let byte_start = utf16_table[u_start as usize];
            let byte_end = utf16_table[u_end as usize];
            let run_utf8 = &text[byte_start..byte_end];

            let mut cluster_map = vec![0u16; run_u16.len()];
            let mut text_props = vec![DWRITE_SHAPING_TEXT_PROPERTIES::default(); run_u16.len()];
            let mut max_glyphs = (run_u16.len() * 3 / 2 + 16).max(16);
            let mut glyph_indices = vec![0u16; max_glyphs];
            let mut glyph_props = vec![DWRITE_SHAPING_GLYPH_PROPERTIES::default(); max_glyphs];
            let mut actual_glyphs = 0u32;

            loop {
                let res = unsafe {
                    self.analyzer.GetGlyphs(
                        PCWSTR(run_u16.as_ptr()),
                        run_u16.len() as u32,
                        &face,
                        false,
                        is_rtl,
                        &script,
                        PCWSTR(locale_w.as_ptr()),
                        None,
                        None,
                        None,
                        0,
                        max_glyphs as u32,
                        cluster_map.as_mut_ptr(),
                        text_props.as_mut_ptr(),
                        glyph_indices.as_mut_ptr(),
                        glyph_props.as_mut_ptr(),
                        &mut actual_glyphs,
                    )
                };
                match res {
                    Ok(()) => break,
                    Err(e) if e.code() == E_NOT_SUFFICIENT_BUFFER => {
                        max_glyphs = max_glyphs
                            .saturating_mul(2)
                            .max(actual_glyphs as usize + 16);
                        glyph_indices.resize(max_glyphs, 0);
                        glyph_props.resize(max_glyphs, DWRITE_SHAPING_GLYPH_PROPERTIES::default());
                    }
                    Err(e) => return Err(format!("GetGlyphs({font_name}): {e}")),
                }
            }
            let glyph_count = actual_glyphs as usize;
            glyph_indices.truncate(glyph_count);
            glyph_props.truncate(glyph_count);

            let mut advances = vec![0.0f32; glyph_count];
            let mut offsets = vec![DWRITE_GLYPH_OFFSET::default(); glyph_count];
            if glyph_count > 0 {
                unsafe {
                    self.analyzer
                        .GetGlyphPlacements(
                            PCWSTR(run_u16.as_ptr()),
                            cluster_map.as_ptr(),
                            text_props.as_mut_ptr(),
                            run_u16.len() as u32,
                            glyph_indices.as_ptr(),
                            glyph_props.as_ptr(),
                            actual_glyphs,
                            &face,
                            request.font_size * scale,
                            false,
                            is_rtl,
                            &script,
                            PCWSTR(locale_w.as_ptr()),
                            None,
                            None,
                            0,
                            advances.as_mut_ptr(),
                            offsets.as_mut_ptr(),
                        )
                        .map_err(|e| format!("GetGlyphPlacements({font_name}): {e}"))?;
                }
            }

            let prop_bits: Vec<u16> = text_props.iter().map(|p| p._bitfield).collect();
            let (clusters, glyph_sources) = clusters_from_dwrite(
                run_utf8,
                byte_start,
                &cluster_map,
                &prop_bits,
                glyph_count,
                is_rtl,
            )?;
            let glyphs = (0..glyph_count)
                .map(|i| ShapedGlyph {
                    glyph_id: glyph_indices[i],
                    source_bytes: glyph_sources[i].clone(),
                    advance: advances[i],
                    x_offset: offsets[i].advanceOffset,
                    y_offset: offsets[i].ascenderOffset,
                })
                .collect();

            runs.push(ShapedRun {
                bytes: byte_start..byte_end,
                font_name,
                font_scale: scale,
                script_id: script.script,
                bidi_level,
                has_variations,
                applied_axes,
                glyphs,
                clusters,
            });
        }

        Ok(ShapedParagraph {
            facts: self.facts(),
            runs,
            platform_breaks: Some(platform_breaks),
        })
    }
}

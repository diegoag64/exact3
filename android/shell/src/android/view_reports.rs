use crate::boundary::handlers::{ExtentRefusal, InsetRefusal, Surface};
use jni::errors::Result;
use jni::objects::JObject;
use jni::strings::JNIStr;
use jni::{jni_sig, jni_str, Env};

macro_rules! insets_entry {
    ($entry:ident, $name:ident, $handler:ident) => {
        $entry!(
            $name,
            $handler,
            (status: JObject<'local>, navigation: JObject<'local>, caption: JObject<'local>, cutout: JObject<'local>, density: f32),
            ([status, navigation, caption, cutout], density)
        );
    };
}

#[cfg(target_os = "android")]
pub(crate) use insets_entry;

pub(crate) fn changed<W: Send + 'static>(
    env: &mut Env<'_>,
    surface: &mut Surface<W>,
    holder: i64,
    width: i32,
    height: i32,
    density: f32,
    at_ns: u64,
) -> Result<()> {
    let reason = match surface.changed(holder, width, height, density, at_ns) {
        Ok(()) => return Ok(()),
        Err(ExtentRefusal::Negative) => jni_str!("Supply nonnegative SurfaceHolder extents."),
        Err(ExtentRefusal::UnsupportedExtent | ExtentRefusal::Projection) => jni_str!(
            "Supply SurfaceHolder extents from 1 to 8192 pixels and a finite positive density that preserves the pixel extent and finite insets."
        ),
    };
    refuse_view_report(env, reason)
}

pub(crate) fn insets<W: Send + 'static>(
    env: &mut Env<'_>,
    surface: &mut Surface<W>,
    [status, navigation, caption, cutout]: [JObject<'_>; 4],
    density: f32,
    at_ns: u64,
) -> Result<()> {
    let sides = [
        read_inset_fields(env, &status)?,
        read_inset_fields(env, &navigation)?,
        read_inset_fields(env, &caption)?,
        read_inset_fields(env, &cutout)?,
    ];
    let reason = match surface.insets(sides, density, at_ns) {
        Ok(()) => return Ok(()),
        Err(InsetRefusal::Negative) => jni_str!("Supply nonnegative WindowInsets sides."),
        Err(InsetRefusal::Projection) => jni_str!(
            "Supply a finite positive density that preserves the SurfaceHolder extent and finite insets."
        ),
    };
    refuse_view_report(env, reason)
}

fn read_inset_fields(env: &mut Env<'_>, object: &JObject<'_>) -> Result<[i32; 4]> {
    let mut read = |name| env.get_field(object, name, jni_sig!("I"))?.i();
    Ok([
        read(jni_str!("left"))?,
        read(jni_str!("top"))?,
        read(jni_str!("right"))?,
        read(jni_str!("bottom"))?,
    ])
}

fn refuse_view_report(env: &mut Env<'_>, reason: &JNIStr) -> Result<()> {
    env.throw((jni_str!("java/lang/IllegalStateException"), reason))
}

#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
#[path = "view_reports/tests.rs"]
pub(crate) mod tests;

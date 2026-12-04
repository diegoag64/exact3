use super::{json_kind, Bad, Counts, Got, Numbers, Reader, Selection};
use exact_core::CoreFault;
use exact_plan::collection::{parse_field_pointer, Paging};
use exact_plan::{FetchesRow, Plan, TypesId, Value};
use std::cell::Cell;

pub(super) mod link;

/// The reply and the request URLs that determine where it can page.
pub struct PageReply<'a> {
    pub body: &'a [u8],
    pub headers: &'a [(String, String)],
    pub first_url: &'a str,
    pub current_url: &'a str,
}

/// The projected rows and the next request, absent on the final page.
pub type DecodedPage = (Value, Option<NextRequest>);

#[derive(Debug)]
pub struct NextRequest {
    pub token: String,
    /// Request this URL with the source's existing method and headers.
    pub url: String,
}

#[derive(Debug)]
pub enum PageFailure {
    Rows(Option<super::MappedFieldFailure>),
    CursorShape(String, &'static str),
    Link(&'static str, &'static str),
    CrossOriginNext(String, String, &'static str),
    InvalidRequestUrl,
}

type Cursor = Result<Option<String>, &'static str>;
pub(crate) type CursorSelection<'a> = (&'a [String], &'a Cell<Cursor>);

/// Decode one reply before its rows or continuation are handed to the caller.
pub fn decode_bound_paged(
    plan: &Plan,
    row: &FetchesRow,
    ty: TypesId,
    field_pointers: &[String],
    paging: &Paging,
    reply: PageReply<'_>,
) -> (Result<DecodedPage, PageFailure>, Counts) {
    let cursor = Cell::new(Ok(None));
    let fields = paging.body_cursor();
    let path = fields.and_then(|(pointer, _)| parse_field_pointer(pointer));
    if let Some((pointer, _)) = fields.filter(|_| path.is_none()) {
        let why = PageFailure::CursorShape(pointer.to_owned(), "invalid pointer");
        return (Err(why), Counts::default());
    }
    let (value, mut counts) = crate::with_selection(plan, row, ty, None, |selection| {
        let selection = Selection {
            cursor: path.as_deref().map(|path| (path, &cursor)),
            ..*selection
        };
        if !field_pointers.is_empty() {
            return super::select_mapped(reply.body, &selection, field_pointers);
        }
        let mut failure = None;
        let (rows, counts) = super::select_spelled(reply.body, &selection, &mut failure);
        (rows.map(Ok).or_else(|| failure.map(Err)), counts)
    });
    let page = (|| {
        let rows = value
            .ok_or(PageFailure::Rows(None))?
            .map_err(|why| PageFailure::Rows(Some(why)))?;
        if !super::conforms_spelled(plan, ty, &rows) {
            return Err(PageFailure::Rows(None));
        }
        let next = if let Some((pointer, param)) = fields {
            cursor
                .into_inner()
                .map_err(|actual| PageFailure::CursorShape(pointer.to_owned(), actual))?
                .map(|token| cursor_request(reply.first_url, param, token))
        } else {
            link::next(&reply, &mut counts, false)?.map(|url| NextRequest {
                token: url.clone(),
                url,
            })
        };
        Ok((rows, next))
    })();
    (page, counts)
}

fn cursor_request(base: &str, name: &str, token: String) -> NextRequest {
    let separator = match base.split_once('?') {
        None => "?",
        Some((_, query)) if !query.is_empty() && !query.ends_with('&') => "&",
        _ => "",
    };
    let (name, value) = (crate::encode(name), crate::encode(&token));
    NextRequest {
        token,
        url: format!("{base}{separator}{name}={value}"),
    }
}

pub(super) fn walk<P: Numbers>(
    r: &mut Reader<'_, P>,
    selection: &Selection<'_>,
    path: &[String],
    depth: usize,
    items: bool,
    cursor: bool,
) -> Result<(Got, Cursor), CoreFault> {
    if !cursor {
        return Ok((r.pointer(selection, depth, depth)?, Ok(None)));
    }
    r.json.space();
    if items {
        r.failed_row = None;
    }
    let byte = r.json.peek().ok_or(Bad)?;
    let Some(key) = path.get(depth) else {
        return Ok((None, read_cursor(r, depth, byte)?));
    };
    let item = selection
        .pointer
        .get(depth)
        .filter(|_| items)
        .map(String::as_str);
    let names = [key.as_str(), item.unwrap_or(key)];
    let mut found = (None, Ok(None));
    r.children(names, depth, |r, index| {
        let items = item == Some(names[index]);
        let cursor = index == 0;
        let (rows, token) = walk(r, selection, path, depth + 1, items, cursor)?;
        if items {
            found.0 = rows;
        }
        if cursor {
            found.1 = token;
        }
        Ok(())
    })?;
    Ok(found)
}

fn read_cursor<P: Numbers>(
    r: &mut Reader<'_, P>,
    depth: usize,
    byte: u8,
) -> Result<Cursor, CoreFault> {
    if matches!(byte, b'-' | b'0'..=b'9') {
        super::bound::lexeme!(r);
        return Ok(Err("number"));
    }
    if byte != b'"' {
        r.skip(depth)?;
        return Ok(if byte == b'n' {
            Ok(None)
        } else {
            Err(json_kind(byte))
        });
    }
    let mut text = String::new();
    r.json.string(|part| {
        if text.len() <= 4096 {
            text.push_str(part);
        }
        Ok(())
    })?;
    Ok(match text.len() {
        0 => Ok(None),
        1..=4096 => Ok(Some(text)),
        _ => Err("string over 4096 bytes"),
    })
}

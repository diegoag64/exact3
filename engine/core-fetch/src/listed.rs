//! The decoder of a plan with a keyed region that matches at the places of a fetched list
//! (LLP 1190 C9.2): asked by a resource whose list it decodes, it names the places that
//! differ from the held one.
use super::*;
use exact_core_data::FetchReply;

/// `link` for such a plan, with the decoder its links name: [`listed`], told the resources
/// that ask.
pub const fn listing(link: FetchLink, reply: FetchReply) -> FetchLink {
    FetchLink { reply, ..link }
}

/// The declared sources' own reply to a target that holds no list. One that holds a list asks
/// with that list in a record beside its resource, and is answered by the reply's landing: the
/// reply, its places, and the held list and resource again. Where `asks` names the resource
/// and the reply is another list than the held one, its places are the list of those at which
/// it does not share the held list's element, in order, every place past the held length among
/// them. The places of any other landing are unit.
#[inline]
pub fn listed(
    plan: &Plan,
    row: &FetchesRow,
    ty: TypesId,
    body: &[u8],
    held: Option<&Value>,
    asks: fn(&Plan, u32) -> bool,
) -> Option<Value> {
    let (held, resource) = match held {
        Some(Value::Record(ask)) if plan.type_(ty).kind == exact_plan::TypeKind::List => {
            (ask.first(), ask.get(1).and_then(Value::as_number))
        }
        held => (held, None),
    };
    let value = selected::<select::Converted>(plan, row, ty, body, held).0?;
    let asked = resource.is_some_and(|resource| asks(plan, resource as u32));
    let mut places = Vec::new();
    let shared = conforming(plan, ty, &value, held, asked.then_some(&mut places))?;
    let Some(resource) = resource else {
        return Some(value);
    };
    let places = match asked && !shared {
        true => Value::list(places),
        false => Value::Unit,
    };
    let held = held?.clone();
    let resource = Value::Number(resource);
    Some(Value::record(vec![value, places, held, resource]))
}

/// [`conforms`], answering whether `held` is `v`, and telling `places` each place of a list
/// whose element the held one does not share: the one traversal of the two lists finds both.
#[inline]
fn conforming(
    plan: &Plan,
    ty: TypesId,
    v: &Value,
    held: Option<&Value>,
    mut places: Option<&mut Vec<Value>>,
) -> Option<bool> {
    if held.is_some_and(|h| select::identical(v, h)) {
        return Some(true);
    }
    let row = plan.type_(ty);
    match (row.kind, v, held) {
        (exact_plan::TypeKind::List, Value::List(items), Some(Value::List(kept))) => {
            let elem = row.elem?;
            if plan.list_length_violation(ty, items.len()).is_some() {
                return None;
            }
            for (i, item) in items.iter().enumerate() {
                let shared = conforming(plan, elem, item, kept.get(i), None)?;
                if let (false, Some(places)) = (shared, &mut places) {
                    places.push(Value::Number(i as f64));
                }
            }
            Some(false)
        }
        _ => v.conforms(plan, ty).then_some(false),
    }
}

#[cfg(test)]
pub(crate) mod tests;

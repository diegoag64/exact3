#![allow(dead_code)]
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum V {
    Num(f64),
    Str(String),
    Bool(bool),
    Arr(Vec<V>),
    Nil,
}
pub(crate) fn n(v: f64) -> V {
    V::Num(v)
}
pub(crate) fn s(v: &str) -> V {
    V::Str(v.to_owned())
}
pub(crate) fn b(v: bool) -> V {
    V::Bool(v)
}
pub(crate) fn a(v: Vec<V>) -> V {
    V::Arr(v)
}
pub(crate) fn nil() -> V {
    V::Nil
}
pub(crate) fn number(v: V) -> f64 {
    if let V::Num(n) = v {
        n
    } else {
        panic!("expected number; fix the source type")
    }
}
pub(crate) fn items(v: V) -> Vec<V> {
    if let V::Arr(v) = v {
        v
    } else {
        panic!("expected list; fix the source type")
    }
}
pub(crate) fn truth(v: V) -> bool {
    if let V::Bool(v) = v {
        v
    } else {
        panic!("expected bool; fix the source guard")
    }
}
pub(crate) fn nth(v: V, i: V) -> V {
    match v {
        V::Arr(xs) => xs.get(number(i) as usize).cloned().unwrap_or(V::Nil),
        V::Nil => V::Nil,
        _ => panic!("expected list or absent value; fix the source access"),
    }
}
pub(crate) fn put(v: V, i: V, x: V) -> V {
    let mut xs = items(v);
    xs[number(i) as usize] = x;
    a(xs)
}
pub(crate) fn len(v: V) -> V {
    n(items(v).len() as f64)
}
pub(crate) fn append(v: V, x: V) -> V {
    let mut xs = items(v);
    xs.push(x);
    a(xs)
}
pub(crate) fn take(v: V, i: V) -> V {
    a(items(v).into_iter().take(number(i) as usize).collect())
}
pub(crate) fn indexed(v: V) -> V {
    a(items(v)
        .into_iter()
        .enumerate()
        .map(|(i, x)| a(vec![n(i as f64), x]))
        .collect())
}
pub(crate) fn fold(v: V, acc: V, f: fn(V, V) -> V) -> V {
    items(v).into_iter().fold(acc, f)
}
pub(crate) fn is_arr(v: V) -> V {
    b(matches!(v, V::Arr(_)))
}
pub(crate) fn eq(x: V, y: V) -> V {
    b(x == y)
}
pub(crate) fn ne(x: V, y: V) -> V {
    b(x != y)
}
pub(crate) fn lt(x: V, y: V) -> V {
    b(number(x) < number(y))
}
pub(crate) fn le(x: V, y: V) -> V {
    b(number(x) <= number(y))
}
pub(crate) fn both(x: V, y: V) -> V {
    b(truth(x) && truth(y))
}
pub(crate) fn either(x: V, y: V) -> V {
    b(truth(x) || truth(y))
}
pub(crate) fn neg(x: V) -> V {
    b(!truth(x))
}
pub(crate) fn add(x: V, y: V) -> V {
    n(number(x) + number(y))
}
pub(crate) fn sub(x: V, y: V) -> V {
    n(number(x) - number(y))
}
pub(crate) fn mul(x: V, y: V) -> V {
    n(number(x) * number(y))
}
pub(crate) fn div(x: V, y: V) -> V {
    n(number(x) / number(y))
}
pub(crate) fn rem(x: V, y: V) -> V {
    n(number(x) % number(y))
}
pub(crate) fn flr(x: V) -> V {
    n(number(x).floor())
}
pub(crate) fn trunc(x: V) -> V {
    n(number(x).trunc())
}
pub(crate) fn finite(x: V) -> V {
    b(number(x).is_finite())
}
pub(crate) fn utf16(x: V) -> V {
    if let V::Str(s) = x {
        n(s.encode_utf16().count() as f64)
    } else {
        panic!("expected text; fix the source type")
    }
}
pub(crate) fn cat(x: V, y: V) -> V {
    if let (V::Str(x), V::Str(y)) = (x, y) {
        V::Str(x + &y)
    } else {
        panic!("expected text; fix the source type")
    }
}
pub(crate) fn decimal(x: V) -> V {
    let x = number(x);
    if x == 0.0 {
        s("0")
    } else {
        s(&format!("{x:.0}"))
    }
}
pub(crate) fn seq(x: V) -> V {
    a((0..number(x) as usize).map(|i| n(i as f64)).collect())
}

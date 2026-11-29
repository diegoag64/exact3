//! Plan codecs and call settlement shared by generated module bindings.
pub use exact_js_vm::Realm;
pub use exact_js_vm_api::{
    platform::DeclaredHostEntry, Host, HostArg, HostValue, Refusal, Shape, Value,
};
use exact_js_vm_api::{CallId, CallOutcome, Failure, JsRealm, TurnOutcome};
use std::marker::PhantomData;

pub trait Binding: Sized {
    fn shape() -> Shape;
    fn into_plan(self) -> Result<Value, Refusal>;
    fn from_plan(value: &Value) -> Result<Self, Refusal>;
}

pub fn mismatch(expected: &str) -> Refusal {
    Refusal::new("Shape", format!("expected {expected} in the plan value"))
}
impl Binding for () {
    fn shape() -> Shape {
        Shape::Unit
    }
    fn into_plan(self) -> Result<Value, Refusal> {
        Ok(Value::Unit)
    }
    fn from_plan(value: &Value) -> Result<Self, Refusal> {
        match value {
            Value::Unit => Ok(()),
            _ => Err(mismatch("unit")),
        }
    }
}
impl Binding for String {
    fn shape() -> Shape {
        Shape::String
    }
    fn into_plan(self) -> Result<Value, Refusal> {
        Ok(Value::str(&self))
    }
    fn from_plan(value: &Value) -> Result<Self, Refusal> {
        value
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| mismatch("string"))
    }
}
impl Binding for bool {
    fn shape() -> Shape {
        Shape::Bool
    }
    fn into_plan(self) -> Result<Value, Refusal> {
        Ok(Value::Bool(self))
    }
    fn from_plan(value: &Value) -> Result<Self, Refusal> {
        match value {
            Value::Bool(b) => Ok(*b),
            _ => Err(mismatch("boolean")),
        }
    }
}
impl Binding for f64 {
    fn shape() -> Shape {
        Shape::Number
    }
    fn into_plan(self) -> Result<Value, Refusal> {
        if self.is_finite() {
            Ok(Value::Number(self))
        } else {
            Err(mismatch("finite number"))
        }
    }
    fn from_plan(value: &Value) -> Result<Self, Refusal> {
        match value {
            Value::Number(n) if n.is_finite() => Ok(*n),
            _ => Err(mismatch("finite number")),
        }
    }
}
impl<T: Binding> Binding for Vec<T> {
    fn shape() -> Shape {
        Shape::List(Box::new(T::shape()))
    }
    fn into_plan(self) -> Result<Value, Refusal> {
        self.into_iter()
            .map(T::into_plan)
            .collect::<Result<_, _>>()
            .map(Value::list)
    }
    fn from_plan(value: &Value) -> Result<Self, Refusal> {
        let Value::List(items) = value else {
            return Err(mismatch("list"));
        };
        items.iter().map(T::from_plan).collect()
    }
}
impl<T: Binding> Binding for Option<T> {
    fn shape() -> Shape {
        Shape::Option(Box::new(T::shape()))
    }
    fn into_plan(self) -> Result<Value, Refusal> {
        Ok(self
            .map(T::into_plan)
            .transpose()?
            .map_or(Value::NONE, Value::some))
    }
    fn from_plan(value: &Value) -> Result<Self, Refusal> {
        let Value::Option(v) = value else {
            return Err(mismatch("option"));
        };
        v.as_deref().map(T::from_plan).transpose()
    }
}

pub struct HostBinding {
    pub module: &'static str,
    pub name: &'static str,
    pub operation: u32,
    pub asynchronous: bool,
    pub parameters: Vec<(&'static str, Shape)>,
}
impl HostBinding {
    pub fn entry(&self) -> DeclaredHostEntry<'_> {
        DeclaredHostEntry {
            module: self.module,
            name: self.name,
            operation: self.operation,
            asynchronous: self.asynchronous,
            parameters: &self.parameters,
        }
    }
}

pub fn argument<T: Binding>(arg: &HostArg, path: &str) -> Result<T, Refusal> {
    if let HostArg::Plan(value, shape) = arg {
        if *shape == T::shape() {
            return T::from_plan(value)
                .map_err(|e| Refusal::new("Shape", format!("{path}: {}", e.message)));
        }
    }
    Err(Refusal::new(
        "Shape",
        format!("{path}: expected declaration {:?}", T::shape()),
    ))
}
pub enum TypedCall<T> {
    Settled(Result<T, Failure>),
    Pending(Pending<T>),
}
pub struct Pending<T> {
    pub id: CallId,
    answer: PhantomData<T>,
}
impl<T: Binding> Pending<T> {
    /// Take this call's settlement, leaving every other caller's settlement in place.
    pub fn take(&self, turn: &mut TurnOutcome) -> Option<Result<T, Failure>> {
        let i = turn.settled.iter().position(|(id, _)| *id == self.id)?;
        Some(decode(turn.settled.remove(i).1))
    }
}
fn decode<T: Binding>(answer: Result<Value, Failure>) -> Result<T, Failure> {
    T::from_plan(&answer?).map_err(Failure::from)
}

pub fn call<T: Binding>(
    realm: &mut Realm,
    name: &str,
    args: &[Value],
    shapes: &[Shape],
    host: &mut dyn Host,
) -> TypedCall<T> {
    match realm.start_call(name, args, shapes, &T::shape(), host) {
        CallOutcome::Pending(id) => TypedCall::Pending(Pending {
            id,
            answer: PhantomData,
        }),
        CallOutcome::Settled(answer) => TypedCall::Settled(decode(answer)),
    }
}

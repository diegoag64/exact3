use super::*;
use descriptors::{Descriptor, CONFIGURE, ENUMERATE, WRITE};
use exact_js_builtins_core::{Group, Operation};
use heap::type_error;
use seam::Key;

const STACK_PROTOTYPE: u32 = (1 << 18) | 10;

pub(super) fn intrinsic_identity(heap: &Heap, class: V) -> Option<u32> {
    class.handle_id(K::Class)?;
    let constructor = heap.words(class).ok()?.next()?;
    let (Group::Errors, _) = constructor.core_operation()? else {
        return None;
    };
    Some(u32::from(constructor.core_id()?))
}

impl Realm {
    /// Opt in to instruction positions for throws during the current turn.
    /// These observations are kept outside the realm image.
    pub fn with_throw_sites(mut self) -> Self {
        self.throw_sites = Some(VecDeque::with_capacity(32));
        self
    }

    pub fn throw_site(&self, handle: &ThrownHandle) -> Result<Option<(u32, u32)>, Refusal> {
        let value = self.retained_throw(handle)?;
        Ok(self.throw_sites.as_ref().and_then(|sites| {
            sites
                .iter()
                .find_map(|&(seen, function, pc)| (seen == value).then_some((function, pc)))
        }))
    }

    pub(super) fn record_throw_site(&mut self, value: V, function: u32, pc: u32) {
        if let Some(sites) = &mut self.throw_sites {
            if sites.len() == 32 {
                sites.pop_front();
            }
            sites.push_back((value, function, pc));
        }
    }

    /// The stack captured by the VM when this retained error was created.
    /// Reading it executes no getter.
    pub fn thrown_stack(&mut self, handle: &ThrownHandle) -> Run<Option<String>> {
        let error = self.retained_throw(handle)?;
        let Some(bag) = error
            .reference()
            .and_then(|(_, id)| self.state.private.get(&id))
        else {
            return Ok(None);
        };
        let Some((_, stack)) = self.property(*bag, Key::Name(ERROR_DATA))? else {
            return Ok(None);
        };
        Ok(Some(
            String::from_utf8_lossy(self.state.heap.bytes(stack)?).into_owned(),
        ))
    }

    pub(super) fn error_class(&mut self, identity: V) -> Run<V> {
        let Some((Group::Errors, operation)) = identity.core_operation() else {
            return Err(type_error());
        };
        let key = u32::from(identity.core_id().unwrap());
        if let Some(&class) = self.state.intrinsics.get(&key) {
            return Ok(class);
        }
        let parent = if operation == Operation::NewError {
            V::NULL
        } else {
            self.error_class(V::builtin("errors", b"Error").unwrap())?
        };
        let name = operation.name().as_bytes();
        let length = if operation == Operation::NewAggregateError {
            2
        } else {
            1
        };
        let class = self.new_class(identity, parent, name, length)?;
        let proto = self.word(class, K::Class, 2)?;
        let label = self.text(name)?;
        self.named_hidden(proto, b"name", label)?;
        let empty = self.text(b"")?;
        self.named_hidden(proto, b"message", empty)?;
        if operation == Operation::NewError {
            let get = self.builtin_function(
                V::builtin("error-stack", b"get stack").unwrap(),
                b"get stack",
                0,
            )?;
            self.root(get)?;
            let set = self.builtin_function(
                V::builtin("error-stack", b"set stack").unwrap(),
                b"set stack",
                1,
            )?;
            let stack = self.record(K::Getter, &[get, set], None)?;
            self.named_flags(proto, b"stack", stack, CONFIGURE)?;
            self.remember_intrinsic(STACK_PROTOTYPE, proto)?;
        }
        self.remember_intrinsic(key, class)?;
        Ok(class)
    }

    #[cold]
    pub(super) fn thrown_value(&mut self, header: &str) -> Run<V> {
        if let Some(value) = self.thrown.take() {
            return Ok(value);
        }
        let (name, message) = header.split_once(':').unwrap_or((header, ""));
        let Some(identity) = V::builtin("errors", name.as_bytes()) else {
            return self.text(header.as_bytes());
        };
        let class = self.error_class(identity)?;
        let object = self.instance(self.word(class, K::Class, 2)?)?;
        self.root(object)?;
        let message = message.strip_prefix(' ').unwrap_or(message);
        let message = self.text(message.as_bytes())?;
        self.named_hidden(object, b"message", message)?;
        self.save_error_stack(object, header.as_bytes())?;
        Ok(object)
    }

    pub(super) fn save_error_stack(&mut self, object: V, header: &[u8]) -> Run<()> {
        let stack = self.stack_text(header)?;
        self.root(stack)?;
        if self.state.intrinsics.contains_key(&STACK_PROTOTYPE) {
            let bag = self.private_bag(object)?;
            self.named_hidden(bag, ERROR_DATA, stack)
        } else {
            // A restored prototype from an older image has no accessor.
            self.mark_slot(object, ERROR_DATA)?;
            self.named_hidden(object, b"stack", stack)
        }
    }

    pub(super) fn error_stack(
        &mut self,
        op: Operation,
        receiver: V,
        value: V,
        host: &mut dyn Host,
    ) -> Run<V> {
        if !receiver.is_object() {
            return Err(type_error());
        }
        if op == Operation::GetStack {
            let Some(bag) = receiver
                .reference()
                .and_then(|(_, id)| self.state.private.get(&id))
                .copied()
            else {
                return Ok(V::UNDEFINED);
            };
            return Ok(self
                .property(bag, Key::Name(ERROR_DATA))?
                .map(|(_, value)| value)
                .filter(|value| value.handle_id(K::String).is_some())
                .unwrap_or(V::UNDEFINED));
        }
        if value.handle_id(K::String).is_none()
            || self.state.intrinsics.get(&STACK_PROTOTYPE) == Some(&receiver)
        {
            return Err(type_error());
        }
        let key = self.text(b"stack")?;
        self.root(key)?;
        let stored = if self.internal_descriptor(receiver, key, host)?.is_some() {
            self.internal_set(receiver, key, value, receiver, host)?
        } else {
            let mut desc = Descriptor::with_value(value);
            desc.flag(CONFIGURE | ENUMERATE | WRITE, true);
            self.internal_define(receiver, key, desc, host)?
        };
        if !stored {
            return Err(type_error());
        }
        Ok(V::UNDEFINED)
    }

    #[cold]
    /// The most derived intrinsic error class on `value`'s prototype chain,
    /// by its internal prototype links: no getter or proxy trap runs, and a
    /// proxy ends the walk.
    pub(super) fn error_class_of(&self, value: V) -> Run<Option<String>> {
        const NAMES: [&str; 8] = [
            "Error",
            "EvalError",
            "ReferenceError",
            "TypeError",
            "RangeError",
            "SyntaxError",
            "AggregateError",
            "URIError",
        ];
        let mut prototypes = Vec::new();
        for name in NAMES {
            let identity = V::builtin("errors", name.as_bytes()).ok_or_else(type_error)?;
            let key = u32::from(identity.core_id().ok_or_else(type_error)?);
            if let Some(&class) = self.state.intrinsics.get(&key) {
                prototypes.push((self.word(class, K::Class, 2)?, name));
            }
        }
        if !value.is_object() {
            return Ok(None);
        }
        let mut current = self.proto_of(value)?;
        for _ in 0..4096 {
            if current == V::NULL || current.handle_id(K::Proxy).is_some() {
                break;
            }
            if let Some((_, name)) = prototypes.iter().find(|(p, _)| *p == current) {
                return Ok(Some((*name).to_owned()));
            }
            current = self.proto_of(current)?;
        }
        Ok(None)
    }
    /// The thrown value stays rooted while its text is formatted, since
    /// formatting reserves scratch and can collect.
    pub(super) fn describe_thrown(&mut self, value: V) -> Run<String> {
        let start = self.roots.len();
        self.root(value)?;
        let text = self.describe_rooted(value);
        self.roots.truncate(start);
        text
    }
    fn describe_rooted(&mut self, value: V) -> Run<String> {
        if value.handle_id(K::Instance).is_some() {
            let identity = V::builtin("errors", b"Error").unwrap();
            if let Some(&class) = self
                .state
                .intrinsics
                .get(&u32::from(identity.core_id().unwrap()))
            {
                let error_proto = self.word(class, K::Class, 2)?;
                let mut parent = self.proto_of(value)?;
                while parent != V::NULL {
                    self.spend(1)?;
                    if parent == error_proto {
                        // §20.5.3.4, reading the stored values without
                        // calling getters: an undefined name is "Error", an
                        // undefined message is "".
                        let field = |realm: &mut Self, key, absent: &str| {
                            let v = realm.lookup(value, Key::Name(key))?.unwrap_or(V::UNDEFINED);
                            if v == V::UNDEFINED {
                                Ok::<_, Failure>(absent.to_owned())
                            } else {
                                realm.describe_metered(v)
                            }
                        };
                        let name = field(self, b"name", "Error")?;
                        let message = field(self, b"message", "")?;
                        return Ok(match (name.is_empty(), message.is_empty()) {
                            (_, true) => name,
                            (true, false) => message,
                            _ => format!("{name}: {message}"),
                        });
                    }
                    parent = self.proto_of(parent)?;
                }
            }
        }
        self.describe_metered(value)
    }
    /// The host's text of a thrown value pays for the bytes it copies and
    /// holds them as scratch while it is formatted.
    fn describe_metered(&mut self, value: V) -> Run<String> {
        let bytes = if self.kind_matches(value, K::String) {
            self.state.heap.bytes(value)?.len()
        } else {
            32
        };
        self.pay_work(bytes)?;
        self.scratch_scope(bytes, |realm| Ok(realm.describe(value)))
    }
}

/// Internal slots a built-in tag names (ECMA-262 §20.1.3.6), held in the
/// object's private bag beside the pattern slots a RegExp object keeps there.
pub(super) const ERROR_DATA: &[u8] = b"errorData";
pub(super) const PARAMETER_MAP: &[u8] = b"parameterMap";
const REGEXP_MATCHER: &[u8] = b"regexpCode";

impl Realm {
    pub(super) fn mark_slot(&mut self, object: V, slot: &[u8]) -> Run<()> {
        let bag = self.private_bag(object)?;
        self.named(bag, slot, V::bool(true))
    }

    /// The tag an object's internal slots give it, if any.
    pub(super) fn slot_tag(&mut self, object: V) -> Run<Option<&'static str>> {
        let Some(&bag) = object
            .reference()
            .and_then(|(_, id)| self.state.private.get(&id))
        else {
            return Ok(None);
        };
        for (slot, tag) in [
            (ERROR_DATA, "Error"),
            (PARAMETER_MAP, "Arguments"),
            (REGEXP_MATCHER, "RegExp"),
        ] {
            if self.property(bag, Key::Name(slot))?.is_some() {
                return Ok(Some(tag));
            }
        }
        Ok(None)
    }
}

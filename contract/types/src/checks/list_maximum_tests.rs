use super::{can_unify, Ty};

#[test]
fn bounded_list_compatibility_is_directional_at_each_level() {
    let number = || Box::new(Ty::Number);
    let open = Ty::List(number());
    let short = Ty::BoundedList(number(), 2);
    let long = Ty::BoundedList(number(), 8);
    let text = Ty::BoundedList(Box::new(Ty::String), 2);
    let wrapper: [fn(Ty) -> Ty; 3] = [
        |ty| ty,
        |ty| Ty::Option(Box::new(ty)),
        |ty| Ty::List(Box::new(ty)),
    ];
    for wrap in wrapper {
        for (want, have, accepts) in [
            (&open, &short, true),
            (&short, &open, false),
            (&long, &short, true),
            (&short, &long, false),
            (&short, &short, true),
            (&short, &text, false),
        ] {
            let (want, have) = (wrap(want.clone()), wrap(have.clone()));
            assert_eq!(can_unify(&want, &have), accepts, "{want} accepts {have}");
        }
    }
}

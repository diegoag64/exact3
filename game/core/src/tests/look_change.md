# What a look change refuses

Each refused spelling beside its compiling twin.

```compile_fail,E0616
use exact_game_core::*;
fn hint(looks: &Looks) {
    for change in looks.changes(0) {
        let _slot = change.slot;
    }
}
```

```
use exact_game_core::*;
fn hint(looks: &Looks) {
    for change in looks.changes(0) {
        let _look = change.look();
    }
}
```

A change is not built outside the core, so its row cannot be paired with
another owner:

```compile_fail,E0451
use exact_game_core::*;
use exact_game_drift::Tint;
fn another_owner<'a>(looks: &'a Looks, other: &'a Owner) {
    for change in looks.changes(0) {
        let moved = LookChange { owner: other, ..change };
        let _ = moved.value::<Tint>();
    }
}
```

```
use exact_game_core::*;
use exact_game_drift::Tint;
fn its_owner(looks: &Looks) {
    for change in looks.changes(0) {
        let copied = change;
        let _ = (copied.owner(), copied.value::<Tint>());
    }
}
```

Nor given another owner or look after it is built, on the change or on a copy:

```compile_fail,E0616
use exact_game_core::*;
use exact_game_drift::Tint;
fn assigned<'a>(looks: &'a Looks, other: &'a Owner) {
    for mut change in looks.changes(0) {
        change.owner = other;
        let _ = change.value::<Tint>();
    }
}
```

```
use exact_game_core::*;
use exact_game_drift::Tint;
fn read<'a>(looks: &'a Looks, other: &'a Owner) {
    for change in looks.changes(0) {
        let _ = (change.owner() == other, change.value::<Tint>());
    }
}
```

```compile_fail,E0616
use exact_game_core::*;
use exact_game_drift::Tint;
fn assigned(looks: &Looks) {
    for change in looks.changes(0) {
        let mut copied = change;
        copied.look = Tint::ID;
        let _ = copied.value::<Tint>();
    }
}
```

```
use exact_game_core::*;
use exact_game_drift::Tint;
fn read(looks: &Looks) {
    for change in looks.changes(0) {
        let copied = change;
        let _ = (copied.look() == Tint::ID, copied.change(), copied.value::<Tint>());
    }
}
```

Nor read in another store: no call takes an owner and a change's row.

```compile_fail,E0599
use exact_game_core::*;
use exact_game_drift::Tint;
fn another_store(looks: &Looks, other: &Looks) {
    for change in looks.changes(0) {
        let _ = other.changed::<Tint>(change.owner(), change);
    }
}
```

```
use exact_game_core::*;
use exact_game_drift::Tint;
fn another_store(looks: &Looks, other: &Looks) {
    for change in looks.changes(0) {
        let _ = other.row::<Tint>(change.owner());
    }
}
```

While a change lives, its store is borrowed and no present changes it:

```compile_fail,E0502
use exact_game_core::*;
use exact_game_drift::Tint;
fn kept(sim: &mut Sim) {
    let change = sim.looks().changes(0).next();
    sim.present(&Settings::default());
    let _ = change.map(|c| c.value::<Tint>());
}
```

```
use exact_game_core::*;
use exact_game_drift::Tint;
fn read_first(sim: &mut Sim) {
    let change = sim.looks().changes(0).next();
    let _ = change.map(|c| c.value::<Tint>().is_some());
    sim.present(&Settings::default());
}
```

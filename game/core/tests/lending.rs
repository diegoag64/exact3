use exact_game_core::*;
#[derive(Clone, Copy, Data)]
struct Value(i32);
components! { saved: [Value] }
struct Example;
impl Game for Example {
    type Args = ();
    fn registration() -> Registration {
        Registration::new().list(list())
    }
    fn setup(w: &mut World, _: &()) {
        for n in [1, 3, 9] {
            w.spawn((Value(n),));
        }
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
}
fn run(f: impl FnOnce(&mut World)) {
    Sim::new::<Example>((), 1, Identity::default())
        .unwrap()
        .edit(f);
}
#[test]
fn other_rows_read_live_values_in_a_write_loop() {
    run(|w| {
        let target = w.query::<&Value>().iter().next().unwrap().0;
        w.for_each_with::<Value>(|e, mut value, others| {
            if e == target {
                value.0 = 10;
            } else {
                value.0 += others.get(target).unwrap().0;
            }
        });
        assert_eq!(
            w.query::<&Value>()
                .iter()
                .map(|(_, v)| v.0)
                .collect::<Vec<_>>(),
            [10, 13, 19]
        );
    });
}
#[test]
fn a_nearest_search_sees_earlier_writes() {
    run(|w| {
        w.for_each_with::<Value>(|_, mut value, others| {
            let distance = others
                .iter()
                .map(|(_, other)| (other.0 - value.0).abs())
                .min()
                .unwrap();
            value.0 += distance;
        });
        assert_eq!(
            w.query::<&Value>()
                .iter()
                .map(|(_, v)| v.0)
                .collect::<Vec<_>>(),
            [3, 3, 15]
        );
    });
}
fn read_world(reader: &OtherRows<'_, Value>, target: Entity) -> i32 {
    reader.get(target).unwrap().0
}
#[test]
fn a_writer_stays_live_across_a_function_reading_another_row() {
    run(|w| {
        let target = w.query::<&Value>().iter().last().unwrap().0;
        w.for_each_with::<Value>(|e, mut value, reader| {
            if e != target {
                let held = &mut value.0;
                *held = 10;
                *held += read_world(&reader, target);
            }
        });
        assert_eq!(
            w.query::<&Value>()
                .iter()
                .map(|(_, v)| v.0)
                .collect::<Vec<_>>(),
            [19, 19, 9]
        );
    });
}

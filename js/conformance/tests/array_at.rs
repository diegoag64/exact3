use exact_js_conformance::{Case, Expect};

#[test]
fn seeded_array_at_reads_one_in_range_property_after_coercion() {
    Case {
        body: r#"
            const values = [1, 2];
            values.links = Object.create(null);
            let effects = '';
            const receiver = {
                get length() { effects += 'l'; return 8; },
                get 7() { effects += 'g'; return 42; },
            };
            const index = { valueOf() { effects += 'i'; return -1.5; } };
            const at = Array.prototype.at;
            return values.at(-1) === 2 && [].at(-1) === undefined &&
                at.call(receiver, index) === 42 && effects === 'lig' &&
                at.call(receiver, Infinity) === undefined && effects === 'ligl' &&
                at.call({length: 2**40, '1099511627775': 17}, -1) === 17;
        "#,
        expect: Expect::Truth,
    }
    .run()
    .unwrap();
}

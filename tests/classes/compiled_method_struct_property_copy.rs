//! §7.2.2, §8.5, §10.4.1: a compiled class method copies a class property of
//! unpacked struct type as a whole (`dst = src; total += dst.a;` in a loop):
//! instance, `this.`, peer-handle, typedef-alias, package-typed, static,
//! inherited, class-local-typedef and type-parameter properties, struct
//! formals, returns and conditionals, and the elements of fixed, queue,
//! dynamic and associative arrays of structs (#1763; the last check is the
//! loop shape of #1772). The plan took such a property for one heap slot,
//! whose copy moved nothing. Expected values are the reference simulator's.

#[test]
fn compiled_method_struct_property_copy() {
    let _ = super::compiled_method_test_env::policies(&[("0", "1000"), ("1", "0"), ("1", "1000")]);
    let sim = xezim::simulate(include_str!("compiled_method_struct_property_copy.sv"), 100)
        .expect("simulate");
    let lines: Vec<String> = sim
        .output
        .iter()
        .map(|o| o.message.trim().to_string())
        .filter(|l| l.starts_with("PASS") || l.starts_with("FAIL"))
        .collect();
    let fails: Vec<&String> = lines.iter().filter(|l| l.starts_with("FAIL")).collect();
    assert!(fails.is_empty(), "{fails:#?}");
    assert_eq!(lines.len(), 33, "{lines:#?}");
    assert_eq!(lines.last().map(String::as_str), Some("PASS all checks"));
}

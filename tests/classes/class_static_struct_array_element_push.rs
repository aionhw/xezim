//! §7.10.2.2, §8.9: an element of a STATIC fixed-size array of unpacked
//! structs keeps its members in the class-qualified store (`box::sarr[k].<m>`).
//! Named bare or through `this.` inside a method, the element resolved to no
//! storage, so `r.push_back(sarr[1])` pushed zeros while `box::sarr[1]`
//! worked. Covers `push_back`, `push_front`, `insert`, variable indices, a 2-D
//! array, an inherited static, a conditional, a nested struct member, a
//! parameterized class's static array and a struct with a queue member. Runs
//! interpreted, compiled at the first call and on the default path. Expected
//! values are the reference simulator's.

#[test]
fn class_static_struct_array_element_push_keeps_members() {
    let _ = super::compiled_method_test_env::policies(&[("0", "1000"), ("1", "0")]);
    let sim = xezim::simulate(
        include_str!("class_static_struct_array_element_push.sv"),
        100,
    )
    .expect("simulate");
    let lines: Vec<String> = sim
        .output
        .iter()
        .map(|o| o.message.trim().to_string())
        .filter(|l| l.starts_with("T|"))
        .collect();
    let expected = [
        "T|qarr 5 2 '{7, 8}",
        "T|r0 11 21 31",
        "T|r1 12 22 32",
        "T|r2 12 22 32",
        "T|r3 11 21 31",
        "T|r4 12 22 32",
        "T|r5 14 24 34",
        "T|r6 14 24 34",
        "T|r7 16 26 36",
        "T|r8 12 22 32",
        "T|r9 11 21 31",
        "T|ri0 22 32",
        "T|ri1 21 31",
        "T|rq 5 2 8",
        "T|cls 2 7",
        "T|p2 2 20",
        "T|p3 3 30",
        "T|copy 11 12",
    ];
    assert_eq!(lines, expected);
}

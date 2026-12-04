//! §7.2.2, §7.10.2, §11.4.11: an element of a class property's fixed, 2-D,
//! queue, dynamic or associative array of unpacked structs keeps its members
//! when it is pushed into a struct queue (`push_back`, `push_front`,
//! `insert`), when a conditional selects it (as arm or as target), and when a
//! nested struct member of one is copied as a whole. Its members live in the
//! object (`<handle>#arr[k].<m>`), not under its spelling, and these copies
//! read zeros (#1772). Expected values are the reference simulator's.

#[test]
fn class_struct_element_push_and_conditional() {
    let _ = super::compiled_method_test_env::policies(&[("0", "1000")]);
    let sim = xezim::simulate(
        include_str!("class_struct_element_push_conditional.sv"),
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
        "T|push_back 11 31 a1 41 / 12 22 / 13 43 / 77 78",
        "T|push_front 11 13 insert 12 10",
        "T|queue 210 q0 / 213 q3",
        "T|dynamic 311 331 assoc 410 420",
        "T|member 21 31 / 0 420",
        "T|cond_push 12 a2 / 312 d2",
        "T|module_push 12 a2",
        "T|cond 212 q2 / 213 q3 / 311 331",
        "T|cond 410 420 / 113 b3 / 111 b1",
        "T|cond 211 q1 / 111 b1",
        "T|module_cond 212 q2",
        "T|nested 222 232 / 223 233 / 223 233",
    ];
    assert_eq!(lines, expected);
}

//! §7.2.2, §10.9.2, §13.4.1: an assignment pattern or a function result
//! assigned to a nested unpacked-struct member held by a class object
//! (`arr[0].inner = '{a: 5, b: 6}`, `q[1].inner = mk(7)`, `one.inner =
//! '{1, 2}`) stores every member. The member's leaves live in the object;
//! the pattern was spread under the member's spelling, which names no
//! storage, and the call's value was stored as one packed value, so the
//! members read 0. Covers fixed, queue, dynamic and associative properties,
//! a variable index, `this.`, a member two levels down, a nested pattern, a
//! struct property, the same stores through a handle from module scope, and
//! string, real, fixed-array and class-handle members. Runs interpreted,
//! compiled at the first call and on the default path. Expected values are
//! the reference simulator's.

fn t_lines(src: &str) -> Vec<String> {
    xezim::simulate(src, 100)
        .expect("simulate")
        .output
        .iter()
        .map(|o| o.message.trim().to_string())
        .filter(|l| l.starts_with("T|"))
        .collect()
}

#[test]
fn class_nested_struct_member_takes_pattern_and_call() {
    let _ = super::compiled_method_test_env::policies(&[("0", "1000"), ("1", "0")]);
    let expected = [
        "T|pat 5 6",
        "T|this 70 71 3",
        "T|qpat 8 9",
        "T|qcall 10 11",
        "T|copy 10 99 11",
        "T|dyn 3 3 0",
        "T|assoc 20 21",
        "T|var 40 41",
        "T|deep 50 51",
        "T|deep2 60 61 62",
        "T|one 80 81",
        "T|untouched 0 0",
        "T|outside 1 90 91 92 93",
        "T|outside2 94 95 2 96 97",
    ];
    assert_eq!(
        t_lines(include_str!("class_nested_struct_member_pattern_call.sv")),
        expected
    );
}

#[test]
fn class_nested_struct_member_pattern_call_member_types() {
    let _ = super::compiled_method_test_env::policies(&[("0", "1000"), ("1", "0")]);
    let expected = [
        "T|p [pattern_string] 1 2 3 1.25",
        "T|c [made_by_call] 4 5 6 2.50",
        "T|d [dflt] 0 0.00",
        "T|h 7 9",
    ];
    assert_eq!(
        t_lines(include_str!(
            "class_nested_struct_member_pattern_call_types.sv"
        )),
        expected
    );
}

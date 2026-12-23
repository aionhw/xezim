//! §7.4.1, §7.4.5, §11.6.1: an element of an unpacked array, and a select
//! into one, has the element's declared width and range. Compiled code sized
//! an element of a function's local array, or a packed element of a design
//! array, as one bit, so `(q[0] + q[1]) >> 7` was 0, and read one bit for
//! `q[0][1]` on a local `logic [1:0][8:0] q [2]`. A local or formal array,
//! queue, dynamic or associative array of `logic [0:8]` was indexed as `[8:0]` in
//! interpreted code too. Verilator prints the same values.

#[test]
fn array_element_selects_have_the_declared_width_and_range() {
    let sim = xezim::simulate(include_str!("array_element_selects.sv"), 1000).unwrap();
    let got: Vec<_> = sim
        .output
        .iter()
        .filter_map(|o| o.message.strip_prefix("T|"))
        .collect();
    let want = [
        "1", "7", "1", "3", "1f3", "1f3", "1f3", "3e6f9", "1f3f3", "10a", "1f3", "3", "1d8", "10a",
        "1ec", "1f7", "0", "c", "1", "f", "5", "7b", "1f", "3e", "1", "1", "1f3", "3e",
        "fffffe0c", "58", "1", "7fffff83", "1", "0", "1", "1", "5", "f", "f", "e8", "3", "3b4eb",
    ]
    .iter()
    .enumerate()
    .map(|(i, v)| format!("{i} {v}"))
    .collect::<Vec<_>>();
    assert_eq!(got, want);
}

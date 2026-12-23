//! §7.4.5, §10.7: an element of a subroutine's or block's array with two or
//! more unpacked dimensions takes its declared width, sign and state count
//! when written. It kept the assigned value's own: `q[1][0] = 8'hff` on a
//! local `logic [3:0] q [2][2]` held eight bits, and `q[0][0]++` from 15
//! gave 16. Verilator prints the same values.

#[test]
fn local_multidim_elements_take_the_declared_type() {
    let sim = xezim::simulate(include_str!("local_multidim_element_width.sv"), 1000).unwrap();
    let got: Vec<_> = sim
        .output
        .iter()
        .filter_map(|o| o.message.strip_prefix("T|"))
        .collect();
    let want = [
        "H 0101",
        "H2 0001",
        "a 0000 4",
        "b 1111",
        "c c c",
        "d 1101 -3",
        "s -4 1",
        "e 0101",
        "g 01110111",
        "h 0110",
        "i 00000007",
        "i2 -1",
        "i3 4",
        "j 1110 1111 0000 0001",
        "k 110 B",
        "k2 001",
        "l 10100101 a 5",
        "l2 95",
        "l3 11111111",
        "m 3.000000",
        "m2 2.500000",
        "n hello 5",
        "o 1.500000",
        "q fffffffffffffffffffffffff",
        "q2 00000000000000000000000ff",
        "r 1111",
        "r2 0000",
        "r3 -56",
        "t 0000000000000005",
        "u 0",
        "u2 1",
        "C 1111 1110 1101",
        "v 1",
        "w 1111 0100",
        "x 1111",
        "x2 1001",
        "y 0011",
        "z 0100",
        "z2 0011",
        "z3 0000",
        "A 00000000000000000000000000000000",
        "B 1001 1100",
        "E 0111",
        "D 0111",
        "F 0111",
        "G 1001",
        "G2 1111",
    ];
    assert_eq!(got, want);
}

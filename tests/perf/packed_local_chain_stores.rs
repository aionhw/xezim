//! §7.4.1, §11.5.1: a blocking store through two or more selects into a
//! register-backed packed local of two or more dimensions (`b[x][y][z] = v`,
//! `r[x][y] = lane`, `r[x][y][7:0] = v`) compiles. It declined compilation
//! (`blocking_frame_target`), so a function with one, such as one that
//! rearranges a state array bit by bit, ran in the interpreter at every
//! call. Each index is checked against its own dimension: one out of
//! range, negative, wider than 32 bits or x/z writes nothing. The bits the
//! store does not write keep their values, z included. The `T|` lines of
//! the first and last tests are Verilator 5.046's. Those of the 4-state
//! test follow the LRM and equal the interpreter's: Verilator keeps no x or
//! z, writes an inner index past its dimension into the next row, cuts a
//! 64-bit index, and evaluates a side-effecting index of `^=` twice.

use std::path::PathBuf;
use std::process::Command;

/// Run `file` (under tests/perf) with inline-failure and fallback reports;
/// its `T|` lines, the functions that did not inline, and the reasons of the
/// process statements that fell back to the interpreter.
fn run(file: &str) -> (Vec<String>, Vec<String>, Vec<String>) {
    let source = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/perf")
        .join(file);
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--no-cache", "-s", "top"])
        .arg(&source)
        .env("XEZIM_PROBE_INLINE", "1")
        .env("XEZIM_FALLBACK_SITES", "1")
        .output()
        .expect("run xezim");
    let mut text = String::from_utf8_lossy(&out.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success(), "simulation failed:\n{text}");
    let t = text
        .lines()
        .filter(|l| l.starts_with("T|"))
        .map(str::to_string)
        .collect();
    let failed = text
        .lines()
        .filter_map(|l| l.strip_prefix("[INLINE-FAIL] fn "))
        .map(|l| l.split_whitespace().next().unwrap_or("").to_string())
        .collect();
    let fallbacks = text
        .lines()
        .filter(|l| l.starts_with("[FALLBACK] stmt"))
        .filter_map(|l| l.split_whitespace().find_map(|w| w.strip_prefix("reason=")))
        .map(str::to_string)
        .collect();
    (t, failed, fallbacks)
}

const CHAIN: &[&str] = &[
    "T|a 0 9c3aa9d1 f00dcafefedcba9889abcc8c 0c000000 00000000",
    "T|b 0 0a8345e1 f00dcafefedcba9889abcd12",
    "T|f 0 3e5697a6 fec28645f1cd89b5a0097354 f10dcafefedcba9889abcd3c f00dcafefedcba9889ab5a3c",
    "T|a 1 6caf124b e01b95fcfdb975bbbb579bd7 9e3b7db9 9e3779b9",
    "T|b 1 1b08834b e01b95fcfdb9759a13579bd7",
    "T|f 1 5209fbe0 fc7bf38ae265ed9540ed194b e01b95fcddb9756b13579bd7 e01b95fcfdb975496b579bd7",
    "T|a 2 1583fdaf c0372b6d2222ea6126af373f 3c6ef272 3c6ef372",
    "T|b 2 5a26a225 c0372b8efb72ea6126af373f",
    "T|f 2 c17fff3f 07f619143bca25d580dacd50 c0372b92fb72ea6122af373f c0372bd97c92ea6126af373f",
    "T|a 3 a114d2e0 8099b9f0f6e5d4c34d5e697f daa66da9 5aa66d2b",
    "T|b 3 97c233df 806eaff0f6e5d4c34d5e697f",
    "T|f 3 48b4aaed 0eec322876944a5500b4657a 806e39f0f6e5d4c34dde697f 806039f0f6e5d4c34d5e697f",
    "T|a 4 7fe2c7c5 00dcaf8eedcba9879abc6000 60dde6e4 78dde6e4",
    "T|b 4 fd1f8e16 00dcaf8eedcba9879abc3fff",
    "T|f 4 c191b14d 1cd864af13d76baaff973578 00ccaf8eedcba9879abc60ff 00dcaf8eedcba9879abc1760",
    "T|a 5 516d205b 01b95f88db9797ffff7b3dfe 171f609d 1715629d",
    "T|b 5 3a9f49be 01b95f88db971d0e357b3dfe",
    "T|f 5 8cfa7451 384f375e26512954012e9567 01b95f88db958f0e357b3dfe 01b95f88db97533a8f7b3dfe",
    "T|a 6 cd1c5127 0372bfa96646a61d6aeb7bfc b54e9656 b54cda56",
    "T|b 6 b9731d52 0372bfa9b759a61d6aeb7bfc",
    "T|f 6 2ab38273 8f9e91bcb3a2ada802a3d584 0372bfa9b736e61d6aeb7bfc 0372bfa92e36a61d6aeb7bfc",
    "T|a 7 6155fdfd 069ddd8c6e5d4c3bd506f7f8 4384540d 5384540f",
    "T|b 7 56821ae5 06f97f8c6e5d4c3bd506f7f8",
    "T|f 7 94170f3f e1c3dd8799bba550fb46aaf6 065d7f8c6e5d4c3bd506fff8 06dd5d8c6e5d4c3bd506f7f8",
    "T|a 8 9e78bff6 0dcafe1adcba9876a3494444 f4bbcd48 f1bbcdc8",
    "T|b 8 98450789 0dcafe1adcba9876a388eff0",
    "T|f 8 9368d307 c28645f1cd89b5a00973ab0b 0dcaff1adcba9876a384eff0 0dcafe1adcba9876a3ccc084",
    "T|a 9 d62eb96c 1b95fd1db9753033739bdfe0 8ff34781 8ff36781",
    "T|b 9 9193a643 1b95fd1db97530ec6d9bdfe0",
    "T|f 9 3dd23416 7bf38ae265ed9540ed19a9d2 1b95fd3db97530ec339bdfe0 1b95fd1db97530f4339bdfe0",
    "T|a 10 da5f3a07 372bfb76aaaa61db2f37bfc0 2e2aca3a 2e2ec13a",
    "T|b 10 8c93702c 372bfb7669ea61db2f37bfc0",
    "T|f 10 1872b9d0 f619143bca25d580dacdad75 372bfb765aea61df2f37bfc0 372bfb769b5a61db2f37bfc0",
    "T|a 11 ec3d046d 7a11119fe5d4c3a45e6f7f80 cc623af1 4c623af3",
    "T|b 11 825c4298 2e57f79fe5d4c3a45e6f7f80",
    "T|f 11 becbf47e ec322876944a5500b4655a67 8157f79fe5d4c3a45e6f7f00 ee8e819fe5d4c3a45e6f7f80",
];

/// The stores compile in functions called from continuous assignments,
/// always_comb and a clocked block, and in a block's own automatic local. A
/// member of a packed struct (`s.a[x][y] = v`), a function's result
/// variable and the functions that select an ascending or offset range are
/// left to the interpreter, and still give the same values.
#[test]
fn stores_through_several_selects_compile() {
    let (t, mut failed, fallbacks) = run("packed_local_chain_stores.sv");
    assert_eq!(t, CHAIN);
    failed.sort();
    failed.dedup();
    assert_eq!(failed, ["build", "put_sm"], "functions that did not inline");
    let mut fallbacks = fallbacks;
    fallbacks.sort();
    // A call of `build` and one of the offset-range functions.
    assert_eq!(
        fallbacks,
        ["Expr_Call_offset_range_select", "blocking_frame_target"],
        "statements that fell back"
    );
}

const FOUR_STATE: &[&str] = &[
    "T|0 q1 z1x0z1x0z1x0z1x0z1x0z1z0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0",
    "T|0 q2 z1x0z1x0z1x0z1x001xz10zxz1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0",
    "T|0 q5 z1x0z1x0zx10zx10zx10zx10z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0",
    "T|0 q7 01110110",
    "T|0 q8 z1x0z1x001111100z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0",
    "T|0 q9 z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0",
    "T|0 q10 z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0",
    "T|0 q11 z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x000111100z1x0z1x0z1x0z1x0z1x0z1x0x1x1x0x0",
    "T|0 c 1 1 1 1 1 1",
    "T|0 f 1 1 1 1 1 1 1",
    "T|1 q1 z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0",
    "T|1 q2 z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x001xz10zxz1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0",
    "T|1 q5 z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0zx10zx10zx10zx10z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0",
    "T|1 q7 01100110",
    "T|1 q8 z1x0z1x0z1x0z1x0z1x0z1x001111100z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0",
    "T|1 q9 z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z11000111100z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0",
    "T|1 q10 z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x00011110000111100z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0",
    "T|1 q11 z1x0z1x000111100z1x0z1x0z1x0z1x0z1x0z1x0x1x1x0x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0",
    "T|1 c 1 1 1 1 1 1",
    "T|1 f 1 1 1 1 1 1 1",
    "T|2 q1 z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1z0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0",
    "T|2 q2 z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x001xz10zxz1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0",
    "T|2 q5 z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1zx10x0zx10zx10zx10zx10z1x0z1x0z1x0z1x0z1x0z1x0",
    "T|2 q7 01100110",
    "T|2 q8 z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0",
    "T|2 q9 z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x000111100z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0",
    "T|2 q10 z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z110z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0",
    "T|2 q11 z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x000111100z1x0z1x0z1x0z1x0z1x0z1x0x1x1x0x0z1x0z1x0z1x0z1x0z1x0z1x0",
    "T|2 c 1 1 1 1 1 1",
    "T|2 f 1 1 1 1 1 1 1",
    "T|q3 z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0",
    "T|q4 z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0",
    "T|q6 z1x0z1x00101z1x0z1x0z1x0z1x0z1x0xxzz0101z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x0z1x1z1x0z1x0z1x0z1x0",
];

/// x and z in the local and in the value, and indices that write nothing.
/// The compound assignment with a side-effecting index stays on the
/// interpreter (`Expr_IncrExprIndex`).
#[test]
fn four_state_and_out_of_range_stores() {
    let (t, failed, fallbacks) = run("packed_local_chain_stores_4state.sv");
    assert_eq!(t, FOUR_STATE);
    assert!(
        failed.iter().all(|f| f == "put_side"),
        "functions that did not inline: {failed:?}"
    );
    assert!(
        fallbacks.iter().all(|r| r == "Expr_IncrExprIndex"),
        "statements that fell back: {fallbacks:?}"
    );
}

const SIGNED: &[&str] = &[
    "T|0 ffff0000 ffff0000 ffff0000",
    "T|1 ffff0300 ffff0300 ffff0300",
    "T|2 ffff0005 ffff0005 ffff0005",
    "T|3 00000800 00000800 00000800",
    "T|4 00000009 00000009 00000009",
    "T|5 ffff0200 ffff0200 ffff0200",
];

/// A local declared signed as a whole is left to the interpreter, and its
/// comparison with 0 after the stores is still signed.
#[test]
fn a_local_signed_as_a_whole() {
    let (t, _, _) = run("packed_local_chain_stores_signed.sv");
    assert_eq!(t, SIGNED);
}

const READ_BACK: &[&str] = &[
    "T|0 86 b9 a1 9f9f 6361 709e 0000afb9 000090e8 0000c846 9e377937",
    "T|1 26 58 68 f33c 91c5 3c3c 0000a76e 00004726 00008d91 372ef372",
    "T|2 42 fb b3 dada 6225 6dda 0000b32b 0000edd2 0000d9d4 daa66da6",
    "T|3 9a 67 06 e678 7287 1818 000058dd 0000b69a 00001722 7e4de6e4",
    "T|4 0e 0c 84 1313 92e8 6c17 00008a9d 00008e1c 0000ea62 17156015",
    "T|5 fe 8d 1d dab5 4a4a b5b5 0000724c 0000affe 0000a9b3 b56cda56",
    "T|6 b2 16 ee 5353 bfac 5453 0000ee0f 00004b1a 00003bf0 53845484",
    "T|7 1a e0 23 2df1 4d0e d1d1 00005fbb 0000531a 00003744 fc8bcdc8",
];

/// §7.4.1, §11.5.1: a part-select of an element dimension (`t[x][3:2]`,
/// `t[x][(i % 3) +: 2]`, and the read of `t[x][y][0 +: 1] ^= v`) read in a
/// function that one of these stores now compiles selects whole elements.
/// It read bits before element selects of packed locals were sized by
/// element, which went unseen while the store sent such a function to the
/// interpreter. A run-time part-select base in the store stays there.
#[test]
fn part_selects_read_beside_the_stores() {
    let (t, failed, _) = run("packed_local_chain_stores_readback.sv");
    assert_eq!(t, READ_BACK);
    assert!(
        failed.iter().all(|f| f == "rb4"),
        "functions that did not inline: {failed:?}"
    );
}

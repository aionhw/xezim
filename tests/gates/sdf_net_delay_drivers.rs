//! §32.4.4, §32.9: a net delay from an SDF file delays the net however it is
//! driven, whether `--sdf` or a run-time `$sdf_annotate` reads the file. Each
//! part of the net takes the delay of its own transition (§28.16).
use std::process::Command;

/// The changes of `n` as `value@time`, for `drivers` of
/// `wire [3:0] n` and `(NETDELAY n (10) (30))`: `v` is 3 at 100 and 0 at 200,
/// `w` is 15 and 0. First with `$sdf_annotate`, then with `--sdf`.
/// Changes before 50 are left out: `--sdf` delays the first X to 0 as well,
/// while `$sdf_annotate` runs after the net has settled.
fn changes(tag: &str, drivers: &str) -> [String; 2] {
    changes_of("[3:0]", tag, drivers)
}

/// As `changes`, for `wire <range> n`.
fn changes_of(range: &str, tag: &str, drivers: &str) -> [String; 2] {
    let dir = std::env::temp_dir().join(format!("xezim_sdf_nd_{tag}_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("d.sdf"),
        "(DELAYFILE (DESIGN \"t\") (DIVIDER /) (TIMESCALE 1ps)\n\
         (CELL (CELLTYPE \"t\") (INSTANCE) (DELAY (ABSOLUTE (NETDELAY n (10) (30))))))\n",
    )
    .unwrap();
    let run = |annotate: &str, args: &[&str]| {
        let src = format!(
            "`timescale 1ps/1ps
primitive u_buf(output o, input i);
  table 0 : 0; 1 : 1; endtable
endprimitive
module two(output [1:0] z, input i); assign z = {{i, i}}; endmodule
module t;
  reg s = 1; reg [1:0] v = 0; reg [3:0] w = 0;
  wire {range} n;
  {drivers}
  // A reader that could be merged with the driver of `n`.
  wire [3:0] r; assign r = ~n;
  always @(n) if ($time > 50) $display(\"C %b@%0d\", n, $time);
  always @(r) if ($time > 50 && r !== ~n) $display(\"C reader %b@%0d\", r, $time);
  initial begin
    {annotate}
    #100 v = 3; w = 15;
    #100 v = 0; w = 0;
    #100 v = 3; w = 15; #5 v = 0; w = 0;    // narrower than the delay
    #100 $finish;
  end
endmodule
"
        );
        std::fs::write(dir.join("t.sv"), src).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_xezim"))
            .current_dir(&dir)
            .args(["--simulate", "--no-cache", "-s", "t", "t.sv"])
            .args(args)
            .output()
            .unwrap();
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .filter_map(|l| l.trim().strip_prefix("C "))
            .collect::<Vec<_>>()
            .join(" ")
    };
    let result = [run("$sdf_annotate(\"d.sdf\", t);", &[]), run("", &["--sdf", "d.sdf"])];
    std::fs::remove_dir_all(dir).unwrap();
    result
}

/// The delay was lost with `$sdf_annotate` when compiled code drives the net.
#[test]
fn a_net_driven_by_an_expression_is_delayed() {
    for (tag, drivers) in [
        ("and", "assign n = w & 4'hf;"),
        ("cond", "assign n = s ? w : 4'h0;"),
        ("name", "assign n = w;"),
    ] {
        assert_eq!(changes(tag, drivers), ["1111@110 0000@230"; 2], "{drivers}");
    }
    assert_eq!(changes("concat", "assign n = {2'b0, v};"), ["0011@110 0000@230"; 2]);
}

/// The delay was lost with `$sdf_annotate` when a driver covers a part-select.
#[test]
fn a_net_driven_through_a_slice_is_delayed() {
    for (tag, drivers) in [
        ("slice", "assign n[1:0] = v; assign n[3:2] = 0;"),
        ("port", "two u(n[1:0], v[0]); assign n[3:2] = 0;"),
        ("lhs", "wire x; assign {x, n} = {s, 2'b0, v};"),
    ] {
        assert_eq!(changes(tag, drivers), ["0011@110 0000@230"; 2], "{drivers}");
    }
}

/// The delay was lost with `$sdf_annotate` when a concatenation drives a
/// one-bit net or includes one.
#[test]
fn a_one_bit_net_in_a_concatenation_is_delayed() {
    for (tag, drivers) in [
        ("one", "assign n = {v[0]};"),
        ("onelhs", "wire x; assign {n, x} = {v[0], s};"),
    ] {
        assert_eq!(changes_of("", tag, drivers), ["1@110 0@230"; 2], "{drivers}");
    }
}

/// Bits that change together with drivers of their own rose or fell with the
/// delay of the other edge.
#[test]
fn each_bit_takes_the_delay_of_its_own_edge() {
    for (tag, drivers) in [
        ("bits", "assign n[0] = v[0]; assign n[1] = v[1]; assign n[3:2] = 0;"),
        ("gates", "buf (n[0], v[0]); buf (n[1], v[1]); assign n[3:2] = 0;"),
        ("udps", "u_buf a(n[0], v[0]); u_buf b(n[1], v[1]); assign n[3:2] = 0;"),
    ] {
        assert_eq!(changes(tag, drivers), ["0011@110 0000@230"; 2], "{drivers}");
    }
    // Bit 1 falls while bit 0 rises.
    let crossed = "assign n[0] = v[0]; assign n[1] = ~v[1]; assign n[3:2] = 0;";
    assert_eq!(
        changes("crossed", crossed),
        ["0011@110 0001@130 0011@210 0010@230"; 2]
    );
}

//! IEEE 1800-2023 §8.23, §8.25: a member access asks whether its receiver is a
//! typedef of some class. Names that no class declares that way are told apart
//! without asking each class of the design.
//! `Simulator::class_table_scans()` counts the lookups that do ask each one.

fn run(src: &str) -> (Vec<String>, u64) {
    let sim = xezim::simulate(src, 100_000).expect("simulate failed");
    let lines = sim.output.iter().map(|o| o.message.clone());
    let lines = lines.filter(|l| l.starts_with("T|")).collect();
    (lines, sim.class_table_scans())
}

/// `n` classes that each read a member of an object they hold as `peer`;
/// `more` declares further classes.
fn readers(n: usize, more: &str) -> String {
    let classes: String = (0..n)
        .map(|i| {
            format!(
                "class reader{i}; item peer = new; function int get(); return peer.v + {i}; endfunction endclass\n"
            )
        })
        .collect();
    let reads: String = (0..n)
        .map(|i| format!("    begin automatic reader{i} r = new; sum += r.get(); end\n"))
        .collect();
    format!(
        "class item; int v = 5; endclass\n{more}{classes}module top;
  int sum;
  initial begin
{reads}    $display(\"T|%0d\", sum);
  end
endmodule"
    )
}

#[test]
fn receivers_are_not_looked_for_in_every_class() {
    let (lines, few) = run(&readers(3, ""));
    assert_eq!(lines, ["T|18"]);
    let (lines, many) = run(&readers(40, ""));
    assert_eq!(lines, ["T|980"]);
    assert_eq!(few, many, "scans grew with the number of classes");
}

/// The name is a typedef of another class, which must not capture it.
#[test]
fn a_typedef_of_another_class_does_not_capture_a_receiver() {
    let other = "class other; typedef item peer; endclass\n";
    assert_eq!(run(&readers(4, other)).0, ["T|26"]);
}

/// §8.25: a class that `layer #(big)` adds while the simulation runs has the
/// typedefs and members of `layer` and of `big`.
#[test]
fn a_class_specialized_at_run_time_is_found() {
    let src = r#"
class item; int v = 5; endclass
class big extends item; int w = 40; endclass
class layer #(type BASE = item) extends BASE;
  typedef logic [11:0] code_t;
  typedef BASE below_t;
  code_t code = 12'hABC;
  function int total(); return v + code; endfunction
  function string below(); below_t b = new; return $sformatf("%0d", b.v); endfunction
endclass
class user;
  item peer = new;
  function int get(); return peer.v; endfunction
  function string late(bit on);
    layer #(big) l;
    layer #(big)::code_t c;
    if (!on) return "none";
    l = new;
    l.w += 1;
    c = '1;
    return $sformatf("%0d %0d %0d %0d %s", l.w, l.total(), $bits(l.code), c, l.below());
  endfunction
endclass
module top;
  initial begin
    automatic user u = new;
    automatic layer d = new;
    $display("T|%0d %0d %s", u.get(), d.total(), u.late(0));
    $display("T|%0d %s", u.get(), u.late(1));
    $display("T|%0d %s %s", d.total(), d.below(), u.late(1));
  end
endmodule"#;
    let expected = [
        "T|5 2753 none",
        "T|5 41 2753 12 4095 5",
        "T|2753 5 41 2753 12 4095 5",
    ];
    assert_eq!(run(src).0, expected);
}

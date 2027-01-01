//! §7.2, §7.4, §8.4: `r.x.e[i]` on an unpacked-struct formal or local first
//! asks whether `r` or `r.x` holds a class handle. That question evaluated
//! the receiver, which packs every member of the struct, so one element read
//! cost as much as the whole struct. `member_receiver_reads` counts those
//! evaluations; a struct of the frame must not take one, whether or not the
//! design has class objects. A handle inside a struct is still followed.

fn run(sv: &str) -> (Vec<String>, u64) {
    let sim = xezim::simulate(sv, 1000).expect("simulation failed");
    let lines = sim.output.iter().map(|o| o.message.clone()).collect();
    (lines, sim.member_receiver_reads())
}

fn design(class_object: bool) -> String {
    let fields: String = (0..60).map(|i| format!("logic [31:0] f{i}; ")).collect();
    let (decl, init) = if class_object {
        ("class C; int v; endclass\n  C keep;", "keep = new;")
    } else {
        ("", "")
    };
    format!(
        r#"
module top;
  typedef logic [3:0] nib_t;
  typedef struct {{ nib_t [7:0] e; nib_t [0:3] up; int last; }} in_t;
  typedef struct {{ {fields} in_t x; }} rec_t;
  {decl}
  function automatic int formal(rec_t r, int k);
    int s = 0;
    for (int i = 0; i < 50; i++) s += r.x.e[(i + k) % 8] * (i + 1) + r.x.up[i % 4];
    return s;
  endfunction
  function automatic int local_copy(rec_t r);
    rec_t c;
    c = r;
    c.x.e[2] = 4'hf;
    return c.x.e[2] * 16 + c.x.e[0];
  endfunction
  rec_t g;
  initial begin
    {init}
    g.x.e = 32'h12345678;
    g.x.up = 16'habcd;
    // The low bits of the packed struct look like the first object's handle.
    g.x.last = 1;
    $display("%0d %0d %0h", formal(g, 0), formal(g, 3), local_copy(g));
    $finish;
  end
endmodule
"#
    )
}

#[test]
fn a_struct_receiver_is_not_evaluated_to_look_for_a_handle() {
    let sum = |k: usize| -> usize {
        (0..50)
            .map(|i| (8 - (i + k) % 8) * (i + 1) + 0xa + i % 4)
            .sum()
    };
    let expected = format!("{} {} f8", sum(0), sum(3));
    for class_object in [false, true] {
        let (lines, reads) = run(&design(class_object));
        assert_eq!(lines, [expected.as_str()], "class object: {class_object}");
        assert_eq!(reads, 0, "class object: {class_object}");
    }
}

#[test]
fn a_handle_held_in_a_struct_is_followed() {
    let (lines, _) = run(r#"
module top;
  typedef logic [3:0] nib_t;
  typedef struct packed { nib_t [3:0] e; } pkt_t;
  class C; pkt_t p; endclass
  typedef struct { int n; C h; } rec_t;
  function automatic int pick(rec_t r, int i);
    return r.h.p.e[i];
  endfunction
  rec_t g;
  initial begin
    g.h = new;
    g.h.p = 16'h4321;
    $display("%0d %0d", pick(g, 0), pick(g, 3));
    $finish;
  end
endmodule
"#);
    assert_eq!(lines, ["1 4"]);
}

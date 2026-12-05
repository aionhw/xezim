//! §7.4.1, §7.4.4, §6.19.3: an element of a packed array of enums (or of
//! packed structs) has the element's type, so it can be assigned to a
//! variable of that enum type without a cast (#1775).
//!
//! The type lint typed a packed array of enums or packed structs as a plain
//! logic vector, and an element select of it as one as well, so every read
//! of an element into an enum was rejected with "cannot assign logic vector
//! to ... of type enum" (§6.19.3). With the element type kept, writes of a
//! plain value or of another enum's member into an element are now rejected
//! as for an unpacked array, as is a missing member of a packed struct array
//! element (§7.2). Expected values and diagnostics are the reference
//! simulator's.

use xezim::simulate;

const PKG: &str = r#"
package pp;
  typedef enum logic [1:0] {VANILLA, CHOCOLATE, STRAWBERRY, PISTACHIO} flavor_t;
  typedef enum logic [1:0] {RAINBOW, PLAIN} other_t;
  typedef flavor_t [3:0] sampler_t;
  typedef struct packed { bit sprinkles; flavor_t scoop; } order_t;
  typedef struct packed { flavor_t [3:0] tub; } freezer_t;
endpackage
"#;

fn lines(src: &str) -> Vec<String> {
    let sim = simulate(src, 100).unwrap_or_else(|e| panic!("must elaborate and run:\n{e}"));
    sim.output
        .iter()
        .map(|o| o.message.clone())
        .filter(|m| m.starts_with("T|"))
        .collect()
}

/// Element reads in every assignment position: declaration initializers, a
/// continuous assignment, blocking and nonblocking assignments, a
/// conditional, multi-dimensional and typedef'd packed arrays, a struct
/// member that is a packed array, function formals, return values and
/// arguments, a class task with a class-scope struct and a variable index,
/// packed struct array elements, an unpacked array of packed enum arrays and
/// a `for` initializer. A whole packed enum array still takes a plain value.
#[test]
fn packed_enum_array_element_reads_are_enum_typed() {
    let src = format!(
        "{PKG}{}",
        r#"
module top;
  import pp::*;
  flavor_t [3:0] board = {PISTACHIO, CHOCOLATE, STRAWBERRY, VANILLA};
  flavor_t init_c = board[1];
  flavor_t cont_c;
  assign cont_c = board[3];
  function automatic flavor_t pick(flavor_t [3:0] b, int i);
    pick = b[i];
  endfunction
  function automatic flavor_t ret(flavor_t [3:0] b);
    return b[2];
  endfunction
  function automatic flavor_t same(flavor_t f);
    return f;
  endfunction
  class bot;
    typedef struct packed { bit s; logic [1:0] slot; flavor_t scoop; } info_t;
    info_t o;
    task serve();
      flavor_t [3:0] fb;
      fb[0] = CHOCOLATE; fb[1] = PISTACHIO;
      o.slot = 2'd1;
      o.scoop = fb[o.slot];
    endtask
  endclass
  initial begin
    flavor_t c, d;
    flavor_t [3:0][1:0] wall;
    sampler_t flight;
    freezer_t fz;
    order_t [3:0] tickets;
    order_t oc;
    flavor_t arr [2][3:0];
    flavor_t [3:0] fb2;
    bot b;
    bit sel;
    #1;
    $display("T|init=%0d cont=%0d", init_c, cont_c);
    c = board[2]; $display("T|plain=%0d", c);
    d <= board[0]; #1 $display("T|nba=%0d", d);
    sel = 1; c = sel ? board[3] : board[1]; $display("T|ternary=%0d", c);
    // Type check only: the value read of a two-dimensional packed enum
    // array element is a separate run-time defect.
    wall[1][0] = STRAWBERRY; c = wall[1][0];
    flight[2] = PISTACHIO; c = flight[2]; $display("T|typedef=%0d", c);
    fz.tub[3] = CHOCOLATE; c = fz.tub[3]; $display("T|member_arr=%0d", c);
    $display("T|pick=%0d ret=%0d arg=%0d", pick(board, 3), ret(board), same(board[1]));
    b = new; b.serve(); $display("T|class=%0d", b.o.scoop);
    tickets[2].scoop = STRAWBERRY; tickets[2].sprinkles = 1;
    oc = tickets[2]; c = tickets[2].scoop; $display("T|struct_arr=%0d %0d %0d", oc.scoop, oc.sprinkles, c);
    oc.scoop = board[3]; $display("T|struct_member=%0d", oc.scoop);
    arr[1][2] = CHOCOLATE; c = arr[1][2]; $display("T|unpacked_of_packed=%0d", c);
    for (flavor_t f = board[1]; f == CHOCOLATE; f = VANILLA) $display("T|for=%0d", f);
    fb2 = 8'h1b; $display("T|whole=%h", fb2);
    fb2[1:0] = 4'h3; $display("T|part=%h", fb2);
    fb2[2] = board[3]; $display("T|elem_to_elem=%h", fb2);
    c = flavor_t'(fb2[0]); $display("T|cast=%0d", c);
    $finish;
  end
endmodule
"#
    );
    assert_eq!(
        lines(&src),
        [
            "T|init=2 cont=3",
            "T|plain=1",
            "T|nba=0",
            "T|ternary=3",
            "T|typedef=3",
            "T|member_arr=1",
            "T|pick=3 ret=1 arg=2",
            "T|class=3",
            "T|struct_arr=2 1 2",
            "T|struct_member=3",
            "T|unpacked_of_packed=1",
            "T|whole=1b",
            "T|part=13",
            "T|elem_to_elem=33",
            "T|cast=3",
        ]
    );
}

fn rejected(body: &str) -> String {
    let src = format!(
        "{PKG}{}",
        r#"
module top;
  import pp::*;
  flavor_t [3:0] fb;
  flavor_t c;
  order_t [3:0] tickets;
  initial begin
"#
    ) + body
        + "\n    $display(\"T|ok\");\n  end\nendmodule\n";
    match simulate(&src, 10) {
        Ok(_) => panic!("must be rejected: {body}"),
        Err(e) => e,
    }
}

/// §6.19.3: an element of a packed enum array takes only its enum's values.
#[test]
fn packed_enum_array_element_writes_are_checked() {
    for body in ["fb[0] = 2'b01;", "fb[0] = RAINBOW;"] {
        let e = rejected(body);
        assert!(
            e.contains("an enum takes only its own members"),
            "{body}: {e}"
        );
    }
}

/// §11.4.12, §6.19.3: a concatenation is never of an enum type, and neither
/// is a part-select or a whole packed struct array element.
#[test]
fn packed_enum_array_non_enum_reads_are_rejected() {
    for body in [
        "c = {fb[0]};",
        "c = {2{fb[0]}};",
        "c = fb[1:0];",
        "c = tickets[0];",
    ] {
        let e = rejected(body);
        assert!(
            e.contains("an enum takes only its own members"),
            "{body}: {e}"
        );
    }
}

/// §7.2: a member select of a packed struct array element names a member.
#[test]
fn packed_struct_array_element_member_is_checked() {
    let e = rejected("tickets[0].sprinklez = 1'b1;");
    assert!(
        e.contains("'sprinklez' is not a member of the struct"),
        "{e}"
    );
}

/// §6.18, §6.19.3: a compilation-unit struct typedef whose member has a
/// compilation-unit enum type keeps the enum type, so a plain value written
/// to the member is rejected and a member of the enum is accepted.
#[test]
fn unit_struct_typedef_member_keeps_its_enum_type() {
    let src = |stmt: &str| {
        format!(
            "typedef enum logic [1:0] {{V, C, S, P}} f_t;\n\
             typedef struct packed {{ bit s; f_t scoop; }} g_t;\n\
             module top;\n  g_t g;\n  f_t x;\n  initial begin {stmt} $display(\"T|ok\"); end\nendmodule\n"
        )
    };
    let e = match simulate(&src("g.scoop = 2'b11;"), 10) {
        Ok(_) => panic!("a plain value into an enum member must be rejected"),
        Err(e) => e,
    };
    assert!(e.contains("an enum takes only its own members"), "{e}");
    assert_eq!(lines(&src("g.scoop = P; x = g.scoop;")), ["T|ok"]);
}

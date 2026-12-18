//! IEEE 1800-2023 §15.4.6, §15.4.8: on a typeless mailbox, `try_get` and
//! `try_peek` return a negative integer when the type of the message
//! variable is not equivalent to the type of the message in the mailbox,
//! and leave the message there. They returned 1 and delivered the message
//! whatever its type.

use xezim::simulate;

fn lines(src: &str) -> Vec<String> {
    simulate(src, 100)
        .expect("simulate failed")
        .output
        .iter()
        .map(|o| o.message.trim().to_string())
        .filter(|l| l.starts_with("R "))
        .collect()
}

#[test]
fn a_message_of_another_type_is_refused_and_kept() {
    let out = lines(
        r#"
module t;
  mailbox mb = new;
  string s;
  int i;
  int rc;
  initial begin
    mb.put(5);
    rc = mb.try_peek(s);
    $display("R peek_string rc_neg=%0d num=%0d", rc < 0, mb.num());
    rc = mb.try_get(s);
    $display("R get_string rc_neg=%0d num=%0d", rc < 0, mb.num());
    rc = mb.try_get(i);
    $display("R get_int rc=%0d i=%0d num=%0d", rc, i, mb.num());
    mb.put("hello");
    rc = mb.try_get(i);
    $display("R literal_to_int rc_neg=%0d num=%0d", rc < 0, mb.num());
    rc = mb.try_get(s);
    $display("R literal_to_string rc=%0d s=%s", rc, s);
  end
endmodule
"#,
    );
    assert_eq!(
        out,
        [
            "R peek_string rc_neg=1 num=1",
            "R get_string rc_neg=1 num=1",
            "R get_int rc=1 i=5 num=0",
            "R literal_to_int rc_neg=1 num=1",
            "R literal_to_string rc=1 s=hello",
        ]
    );
}

#[test]
fn string_real_and_handle_messages_go_only_to_their_own_type() {
    let out = lines(
        r#"
class C; int a = 7; endclass
module t;
  mailbox mb = new;
  string s, src = "hi";
  int i;
  real r, rsrc = 2.5;
  C c, csrc;
  int rc;
  initial begin
    csrc = new;
    mb.put(src);
    rc = mb.try_get(i);
    $display("R string_to_int rc_neg=%0d", rc < 0);
    rc = mb.try_get(s);
    $display("R string_to_string rc=%0d s=%s", rc, s);
    mb.put(rsrc);
    rc = mb.try_get(i);
    $display("R real_to_int rc_neg=%0d", rc < 0);
    rc = mb.try_get(r);
    $display("R real_to_real rc=%0d r=%0.1f", rc, r);
    mb.put(csrc);
    rc = mb.try_get(s);
    $display("R handle_to_string rc_neg=%0d", rc < 0);
    rc = mb.try_get(c);
    $display("R handle_to_handle rc=%0d a=%0d", rc, c.a);
    rc = mb.try_get(i);
    $display("R empty rc=%0d", rc);
  end
endmodule
"#,
    );
    assert_eq!(
        out,
        [
            "R string_to_int rc_neg=1",
            "R string_to_string rc=1 s=hi",
            "R real_to_int rc_neg=1",
            "R real_to_real rc=1 r=2.5",
            "R handle_to_string rc_neg=1",
            "R handle_to_handle rc=1 a=7",
            "R empty rc=0",
        ]
    );
}

#[test]
fn a_parked_put_retains_its_message_type() {
    let source = r#"
module top;
  mailbox box = new(1);
  int first, wrong;
  string msg;
  initial begin
    box.put(17);
    fork
      box.put("parked");
    join_none
    #1;
    box.get(first);
    if (first != 17 || box.try_get(wrong) != -1 || box.num() != 1)
      $fatal(1, "parked message lost its type");
    if (box.try_get(msg) != 1 || msg != "parked")
      $fatal(1, "parked message was lost");
    $display("PARKED_PASS");
    $finish;
  end
endmodule
"#;
    let sim = xezim::simulate(source, 20).expect("simulate");
    assert!(sim.output.iter().any(|o| o.message.trim() == "PARKED_PASS"));
}

/// §6.22.2: equal width, sign and state count allow a transfer between
/// packed integral types. A mismatch leaves the value and destination alone.
#[test]
fn typeless_mailbox_checks_integral_geometry_without_evaluating_selectors() {
    let out = lines(
        r#"
module t;
  mailbox m = new;
  typedef bit signed [31:0] word_t;
  int i = 11;
  int unsigned unsigned_out = 9;
  byte narrow_out = 7;
  logic signed [31:0] four_state_out = 2;
  word_t words[2] = '{12, 13};
  int dst_idx, src_idx, calls;
  function automatic int message();
    calls++;
    return 19;
  endfunction
  initial begin
    if (m.try_put(i) != 1) $fatal(1);
    if (m.try_peek(unsigned_out) != -1 || unsigned_out != 9 ||
        m.try_get(narrow_out) != -1 || narrow_out != 7 ||
        m.try_get(four_state_out) != -1 || four_state_out != 2 ||
        m.num() != 1) $fatal(1, "a non-equivalent type was written");
    if (m.try_peek(words[dst_idx++]) != 1 || dst_idx != 1 ||
        words[0] != 11 || m.num() != 1) $fatal(1);
    if (m.try_get(i) != 1) $fatal(1);
    m.put(words[src_idx++]);
    if (src_idx != 1 || m.try_get(i) != 1 || i != 11) $fatal(1);
    m.put(message());
    if (calls != 1 || m.try_get(i) != 1 || i != 19) $fatal(1);
    $display("R integral PASS");
  end
endmodule
"#,
    );
    assert_eq!(out, ["R integral PASS"]);
}

/// §6.22.2: an enum is distinct from an unrelated enum and from its base.
/// Class handles can be retrieved through a compatible runtime class.
#[test]
fn mailbox_checks_nominal_types_and_shortreal() {
    let out = lines(
        r#"
class A; int x = 9; endclass
class B extends A; endclass
class Other; endclass
module t;
  typedef enum int {One = 1} one_t;
  typedef enum int {Two = 1} two_t;
  typedef one_t alias_t;
  mailbox m = new;
  one_t e = One;
  two_t other_enum;
  alias_t alias_out;
  A a;
  B b;
  Other other;
  int i;
  shortreal short_value = 1.5, short_out;
  real real_out;
  initial begin
    m.put(e);
    if (m.try_get(other_enum) != -1 || m.try_peek(i) != -1 ||
        m.try_get(alias_out) != 1 || alias_out != One) $fatal(1, "enum type");
    m.put(short_value);
    if (m.try_peek(real_out) != -1 || m.try_get(short_out) != 1 ||
        short_out != 1.5) $fatal(1, "shortreal type");
    b = new;
    a = b;
    m.put(a);
    if (m.try_peek(other) != -1 || m.try_get(b) != 1 ||
        b.x != 9) $fatal(1, "class compatibility");
    $display("R nominal PASS");
  end
endmodule
"#,
    );
    assert_eq!(out, ["R nominal PASS"]);
}

/// §15.4.1: typed mailbox arguments are converted to the formal type.
#[test]
fn typed_mailbox_accepts_an_assignment_compatible_argument() {
    let out = lines(
        r#"
module t;
  typedef mailbox #(byte) byte_box;
  byte_box m = new;
  byte out_value;
  initial begin
    m.put(257);
    if (m.try_get(out_value) != 1 || out_value != 1)
      $fatal(1, "typed mailbox did not convert the put argument");
    $display("R typed PASS");
  end
endmodule
"#,
    );
    assert_eq!(out, ["R typed PASS"]);
}

/// §15.4.9: `put` converts its argument to a parameterized mailbox's type,
/// so `try_get` and `try_peek` deliver an integer put to `mailbox #(real)`,
/// a real or enum put to `mailbox #(int)` and a string literal put to a
/// packed mailbox. They returned -1 and left the message in the box.
#[test]
fn typed_mailbox_delivers_a_converted_message() {
    let out = lines(
        r#"
class holder;
  mailbox #(real) box = new;
endclass
module t;
  typedef enum {A, B, C} abc_t;
  mailbox #(real) reals = new;
  mailbox #(int) ints = new, enums = new;
  mailbox #(bit [7:0]) bytes = new;
  holder h = new;
  abc_t e = C;
  real r, rp, rh;
  int i, ip, ie;
  bit [7:0] b;
  int rc[7];
  initial begin
    reals.put(1);
    rc[0] = reals.try_peek(rp);
    rc[1] = reals.try_get(r);
    ints.put(2.5);
    rc[2] = ints.try_peek(ip);
    rc[3] = ints.try_get(i);
    bytes.put("A");
    rc[4] = bytes.try_get(b);
    enums.put(e);
    rc[5] = enums.try_get(ie);
    h.box.put(7);
    rc[6] = h.box.try_get(rh);
    $display("R rc=%0d %0d %0d %0d %0d %0d %0d", rc[0], rc[1], rc[2], rc[3], rc[4], rc[5], rc[6]);
    $display("R r=%0.1f rp=%0.1f i=%0d ip=%0d b=%s ie=%0d rh=%0.1f num=%0d%0d%0d%0d%0d",
             r, rp, i, ip, b, ie, rh, reals.num(), ints.num(), enums.num(), bytes.num(),
             h.box.num());
  end
endmodule
"#,
    );
    assert_eq!(
        out,
        [
            "R rc=1 1 1 1 1 1 1",
            "R r=1.0 rp=1.0 i=3 ip=3 b=A ie=2 rh=7.0 num=00000",
        ]
    );
}

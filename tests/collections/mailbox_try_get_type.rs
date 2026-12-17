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

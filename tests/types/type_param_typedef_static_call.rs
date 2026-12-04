//! IEEE 1800-2023 §8.23, §8.25: a static method called through a class type
//! parameter bound to a typedef of a specialization (or a typedef of that
//! typedef, or a typedef default) runs in that specialization, directly and
//! through its registry typedef. Expected values match the reference
//! simulator.

#[test]
fn static_calls_through_a_type_parameter_bound_to_a_typedef() {
    let sim = xezim::simulate(
        r#"class component;
  int marker;
endclass
class registry #(type T=component);
  static int count;
  static function T create();
    T c=new;
    c.marker+=5;
    count++;
    return c;
  endfunction
  static function int get_count(); return count; endfunction
endclass
class seq_base #(type ITEM_T=int) extends component;
  typedef registry #(seq_base #(ITEM_T)) type_id;
  static function int kind(); return $bits(ITEM_T); endfunction
  function new(); marker=$bits(ITEM_T); endfunction
endclass
typedef seq_base #(byte) byte_seq;
typedef byte_seq byte_seq2;
typedef seq_base #(shortint) short_seq;
class inner #(type S=short_seq);
  static function S make(); return S::type_id::create(); endfunction
  static function int k(); return S::kind(); endfunction
endclass
class agent_base #(type SEQ_T=short_seq);
  SEQ_T sequencer;
  function void build(); sequencer=SEQ_T::type_id::create(); endfunction
  function int nested(); SEQ_T s = inner#(SEQ_T)::make(); return s.marker; endfunction
  function int nested_k(); return inner#(SEQ_T)::k(); endfunction
  function int cnt(); return SEQ_T::type_id::get_count(); endfunction
  function int kind(); return SEQ_T::kind(); endfunction
  static function int skind(); return SEQ_T::kind(); endfunction
  static function SEQ_T smake(); return SEQ_T::type_id::create(); endfunction
endclass
class a1 extends agent_base #(byte_seq); endclass
class a2 extends agent_base #(byte_seq2); endclass
class a3 extends agent_base #(seq_base#(byte)); endclass
class a4 extends agent_base; endclass
module top;
  initial begin
    static a1 x1=new; static a2 x2=new; static a3 x3=new; static a4 x4=new;
    short_seq ss; byte_seq bs;
    x1.build(); x2.build(); x3.build(); x4.build();
    $display("T|build %0d %0d %0d %0d", x1.sequencer.marker, x2.sequencer.marker, x3.sequencer.marker, x4.sequencer.marker);
    $display("T|nested %0d %0d %0d", x1.nested(), x3.nested(), x4.nested());
    $display("T|nk %0d %0d %0d", x1.nested_k(), x3.nested_k(), x4.nested_k());
    $display("T|cnt %0d %0d", x1.cnt(), x4.cnt());
    $display("T|kind %0d %0d %0d %0d %0d", x1.kind(), x2.kind(), x3.kind(), x4.kind(), agent_base#(byte_seq)::skind());
    bs = agent_base#(byte_seq)::smake();
    ss = agent_base#()::smake();
    $display("T|smake %0d %0d", bs.marker, ss.marker);
    bs = byte_seq2::type_id::create();
    $display("T|alias2 %0d %0d", bs.marker, byte_seq::type_id::get_count());
    $finish;
  end
endmodule
"#,
        100,
    )
    .expect("simulate");
    let lines: Vec<_> = sim
        .output
        .iter()
        .map(|line| line.message.as_str())
        .filter(|line| line.starts_with("T|"))
        .collect();
    assert_eq!(
        lines,
        [
            "T|build 13 13 13 21",
            "T|nested 13 13 21",
            "T|nk 8 8 16",
            "T|cnt 5 2",
            "T|kind 8 8 8 16 8",
            "T|smake 13 21",
            "T|alias2 13 7",
        ]
    );
}

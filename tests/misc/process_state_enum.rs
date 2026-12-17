//! §9.7 `process::state` / `std::process::state` enum handling:
//! `.num()`, `.name()`, `.first()`, `.last()`, `.next()`, `.prev()`,
//! chained `p.status().num()` / `process::self().status().name()`, and
//! usage in module, procedural block, function, and class scopes.

use xezim::simulate;

fn t_lines(src: &str, max_time: u64) -> Vec<String> {
    let sim = simulate(src, max_time).expect("simulation failed");
    sim.output
        .iter()
        .map(|o| o.message.clone())
        .filter(|m| m.starts_with("T|"))
        .collect()
}

#[test]
fn process_state_enum_variables_and_chained_status() {
    let src = r#"
module top;
  process me;
  process::state st, s2;
  std::process::state sst;
  initial begin
    st = process::RUNNING;
    $display("T|state_num=%0d", st.num());
    $display("T|state_name=%s", st.name());
    me = process::self();
    s2 = me.status();
    $display("T|s2_name=%s s2_num=%0d", s2.name(), s2.num());
    $display("T|chain=%s:%0d", me.status().name(), me.status().num());
    $display("T|self_chain=%s:%0d", process::self().status().name(), process::self().status().num());
    sst = std::process::KILLED;
    $display("T|sst=%s:%0d", sst.name(), sst.num());
    $display("T|nav=%s,%s,%s,%s",
      st.first().name(), st.last().name(), st.next().name(), st.prev().name());
  end
endmodule
"#;
    assert_eq!(
        t_lines(src, 100),
        vec![
            "T|state_num=5",
            "T|state_name=RUNNING",
            "T|s2_name=RUNNING s2_num=5",
            "T|chain=RUNNING:5",
            "T|self_chain=RUNNING:5",
            "T|sst=KILLED:5",
            "T|nav=FINISHED,KILLED,WAITING,FINISHED",
        ]
    );
}

#[test]
fn process_state_enum_all_literals_and_default_init() {
    let src = r#"
module top;
  process::state s_mod;
  initial begin
    process::state s_loc;
    $display("T|init=%0d:%s,%0d:%s", s_mod, s_mod.name(), s_loc, s_loc.name());
    s_loc = process::FINISHED;  $display("T|F=%s:%0d:%0d", s_loc.name(), s_loc.num(), s_loc);
    s_loc = process::RUNNING;   $display("T|R=%s:%0d:%0d", s_loc.name(), s_loc.num(), s_loc);
    s_loc = process::WAITING;   $display("T|W=%s:%0d:%0d", s_loc.name(), s_loc.num(), s_loc);
    s_loc = process::SUSPENDED; $display("T|S=%s:%0d:%0d", s_loc.name(), s_loc.num(), s_loc);
    s_loc = process::KILLED;    $display("T|K=%s:%0d:%0d", s_loc.name(), s_loc.num(), s_loc);
  end
endmodule
"#;
    assert_eq!(
        t_lines(src, 100),
        vec![
            "T|init=0:FINISHED,0:FINISHED",
            "T|F=FINISHED:5:0",
            "T|R=RUNNING:5:1",
            "T|W=WAITING:5:2",
            "T|S=SUSPENDED:5:3",
            "T|K=KILLED:5:4",
        ]
    );
}

#[test]
fn process_state_enum_in_functions_and_classes() {
    let src = r#"
class C;
  process::state prop_st;
  function process::state check(process::state arg_st);
    process::state loc_st;
    loc_st = arg_st.next();
    prop_st = process::self().status();
    $display("T|cls arg=%s:%0d loc=%s:%0d prop=%s:%0d",
      arg_st.name(), arg_st.num(),
      loc_st.name(), loc_st.num(),
      prop_st.name(), prop_st.num());
    return prop_st;
  endfunction
endclass

module top;
  function process::state get_waiting();
    return process::WAITING;
  endfunction
  initial begin
    C c = new();
    process::state ret;
    $display("T|fn=%s:%0d", get_waiting().name(), get_waiting().num());
    ret = c.check(process::WAITING);
    $display("T|ret=%s:%0d", ret.name(), ret.num());
  end
endmodule
"#;
    assert_eq!(
        t_lines(src, 100),
        vec![
            "T|fn=WAITING:5",
            "T|cls arg=WAITING:5 loc=SUSPENDED:5 prop=RUNNING:5",
            "T|ret=RUNNING:5",
        ]
    );
}

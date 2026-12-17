//! IEEE 1800-2023 §9.7.5: `kill()` on an already-`FINISHED` process is a
//! no-op and must not terminate its live or reparented descendants, whereas
//! `kill()` on a live ancestor still kills reparented descendants.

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
fn kill_on_finished_initial_process_preserves_live_fork_child() {
    let src = r#"
module top;
  process p_c, p_g;
  int g_done = 0;
  initial begin : pc_init
    p_c = process::self();
    begin : cblk
      fork : g_blk
        begin : gbody
          p_g = process::self();
          #20 g_done = 1;
        end
      join_none
    end
    #2;
  end
  initial #5 begin
    $display("T|pre_kill p_c=%0d", (p_c != null));
    p_c.kill();
    $display("T|after_kill_call");
  end
  initial #30 $display("T|g_done=%0d", g_done);
endmodule
"#;
    assert_eq!(
        t_lines(src, 100),
        vec![
            "T|pre_kill p_c=1",
            "T|after_kill_call",
            "T|g_done=1",
        ]
    );
}

#[test]
fn kill_on_finished_fork_child_preserves_reparented_grandchild_while_live_grandparent_kill_reaches_it() {
    let src = r#"
module top;
  process p2, p3, p4;
  int d2 = 0, d3 = 0, d4 = 0;

  // Finished forked child p2: kill(p2) at t=5 is a no-op, grandchild d2 runs.
  initial begin
    fork
      begin
        p2 = process::self();
        fork begin #20 d2 = 1; end join_none
        #2;
      end
    join_none
    #5;
    $display("T|p2_pre=%0d", p2.status());
    p2.kill();
    $display("T|p2_post=%0d", p2.status());
  end

  // Live forked child p3: kill(p3) at t=1 kills both p3 and d3.
  initial begin
    fork
      begin
        p3 = process::self();
        fork begin #20 d3 = 1; end join_none
        #10;
      end
    join_none
    #1;
    p3.kill();
  end

  // Live grandparent p4: intermediate parent finishes at t=2; kill(p4) at t=5 kills reparented d4.
  initial begin
    p4 = process::self();
    fork
      begin
        fork begin #20 d4 = 1; end join_none
        #2;
      end
    join_none
    #30;
    $display("T|unexpected_p4_cont");
  end
  initial #5 p4.kill();

  initial #35 begin
    $display("T|d2=%0d d3=%0d d4=%0d", d2, d3, d4);
    $finish;
  end
endmodule
"#;
    assert_eq!(
        t_lines(src, 100),
        vec![
            "T|p2_pre=0",
            "T|p2_post=0",
            "T|d2=1 d3=0 d4=0",
        ]
    );
}

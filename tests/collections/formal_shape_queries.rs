use xezim::simulate;

/// IEEE 1800 §7.2.1, §11.5.1 and §13.5.1. A collection formal retains
/// the packed dimensions of its elements' members in either lifetime.
#[test]
fn collection_formal_retains_member_part_select_shape() {
    let sim = simulate(
        r#"
module top;
  typedef struct { logic [2:5][7:0] lane; } packet_t;
  function automatic logic [7:0] auto_lane(packet_t p[], int i, int j);
    if ($bits(p[i].lane[j]) != 8) $fatal(1, "automatic width");
    return p[i].lane[j];
  endfunction
  task static static_lane(packet_t p[], int i, int j, output logic [7:0] data);
    if ($bits(p[i].lane[j]) != 8) $fatal(1, "static width");
    data = p[i].lane[j];
  endtask
  initial begin
    packet_t p[] = new[2];
    logic [7:0] actual;
    p[1].lane = 32'h10_a5_29_c4;
    static_lane(p, 1, 3, actual);
    $display("T|%h %h", auto_lane(p, 1, 3), actual);
  end
endmodule
"#,
        10,
    )
    .expect("simulate struct collection formal");
    assert!(sim.output.iter().any(|line| line.message == "T|a5 a5"));
}

/// IEEE 1800 §6.18, §7.4, §7.5, §7.10 and §12.7.3.
#[test]
fn foreach_uses_collection_bounds_of_typedef_formals() {
    let sim = simulate(
        r#"
module top;
  typedef int queue_t[$];
  typedef int dynamic_t[];
  typedef int fixed_t[4:2];
  function automatic int queue_sum(queue_t a);
    int s = 0; foreach (a[i]) s = 10*s + a[i]; return s;
  endfunction
  function automatic int dynamic_sum(dynamic_t a);
    int s = 0; foreach (a[i]) s = 10*s + a[i]; return s;
  endfunction
  function automatic int fixed_sum(fixed_t a);
    int s = 0; foreach (a[i]) s = 10*s + a[i]; return s;
  endfunction
  initial begin
    queue_t queue_data = '{1,2};
    dynamic_t dynamic_data = '{3,4};
    fixed_t fixed_data = '{5,6,7};
    $display("T|%0d %0d %0d", queue_sum(queue_data), dynamic_sum(dynamic_data), fixed_sum(fixed_data));
  end
endmodule
"#,
        10,
    )
    .expect("simulate typedef collection foreach");
    assert!(sim.output.iter().any(|line| line.message == "T|12 34 567"));
}

use xezim::simulate;

/// IEEE 1800 §6.20.2, §8.25 and §20.6.1. Value parameters and class
/// constants retain their declared widths and types without an object.
#[test]
fn specialized_class_constants_keep_the_declared_type() {
    let sim = simulate(
        r#"
module top;
  class c #(int W=3, bit [W-1:0] P=5);
    localparam byte B = 200;
    localparam bit [W:0] Q = '1;
    static function string info();
      return $sformatf("%0d %0d %0d %s", B, $bits(Q), P, $typename(P));
    endfunction
  endclass
  initial begin
    $display("T|%s", c#(8,200)::info());
    $display("T|%s", c#(2,7)::info());
    $display("T|%0d %s", $bits(c#(8,200)::P), $typename(c#(8,200)::P));
  end
endmodule
"#,
        10,
    )
    .expect("simulate specialized class constants");
    let lines: Vec<_> = sim
        .output
        .iter()
        .filter(|line| line.message.starts_with("T|"))
        .map(|line| line.message.as_str())
        .collect();
    assert_eq!(
        lines,
        ["T|-56 9 200 bit[7:0]", "T|-56 3 3 bit[1:0]", "T|8 bit[7:0]"]
    );
}

/// IEEE 1800 §6.18, §7.2.1, §8.25 and §20.6.2. An object's value
/// parameters determine scoped property types, including collection elements.
#[test]
fn packed_property_and_collection_elements_follow_object_specialization() {
    let sim = simulate(
        r#"
module top;
  class box #(int W=8);
    typedef struct packed { logic [W-1:0] data; logic [3:0] tag; } item_t;
  endclass
  class bag #(int N=3);
    typedef box#(.W(N))::item_t payload_t;
    payload_t item;
    box#(N)::item_t q[$], a[2];
    function void check_item();
      q.push_back('0);
      q[0].data = '1;
      q[0].tag = 4'h3;
      a[0] = '0;
      a[0].data = '1;
      a[0].tag = 4'h3;
      item.data = '1;
      item.tag = 4'h3;
      $display("T|%0d %0d %0d %h %h %h", $bits(item), $bits(q[0]), $bits(a[0]),
               16'(item), 16'(q[0]), 16'(a[0]));
    endfunction
  endclass
  class child #(int N=4) extends bag#(N+2); endclass
  initial begin
    bag#(5) wide = new;
    bag#() narrow = new;
    child#() derived = new;
    wide.check_item();
    narrow.check_item();
    derived.check_item();
    wide.check_item();
  end
endmodule
"#,
        10,
    )
    .expect("simulate object-specialized packed properties");
    let lines: Vec<_> = sim
        .output
        .iter()
        .filter(|line| line.message.starts_with("T|"))
        .map(|line| line.message.as_str())
        .collect();
    assert_eq!(
        lines,
        [
            "T|9 9 9 01f3 01f3 01f3",
            "T|7 7 7 0073 0073 0073",
            "T|10 10 10 03f3 03f3 03f3",
            "T|9 9 9 01f3 01f3 01f3"
        ]
    );
}

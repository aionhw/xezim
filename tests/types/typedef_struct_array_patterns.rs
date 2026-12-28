//! §6.18, §10.9.1, §10.9.2: an assignment pattern for a variable whose typedef
//! is an array has one item per element, whatever number of members or bits the
//! element type has.
use xezim::simulate;

const TYPES: &str = "typedef struct { int a; int b; } st;
typedef st stq[$]; typedef st std[]; typedef st stf[3]; typedef stq chain;
typedef struct { int a; int b; } inline_q[$]; typedef bit [1:0] bits_q[$];
package pk; typedef struct { int a; int b; } pt; typedef pt ptq[$]; endpackage\n";

#[test]
fn one_item_per_element() {
    let src = format!(
        "{TYPES}{}",
        r#"module t;
  st v; stq q; std d; stf f; chain c; pk::ptq p; stq rows[2];
  inline_q qi = '{'{1,2}, '{3,4}, '{5,6}}; bits_q bi = '{1,2,3};
  stf w; assign w = '{v, v, v};
  function automatic void local_init(st x); stq l = '{x}; $display("local %p", l); endfunction
  initial begin
    v = '{1,2};
    q = '{v}; $display("queue %p", q);
    q = '{v, v, v}; $display("three %p", q);
    q = '{'{3,4}}; $display("nested %p", q);
    q = stq'{v}; $display("typed %p", q);
    d = '{v}; $display("dynamic %p", d);
    f = '{v, v, v}; $display("fixed %p", f);
    c = '{v}; $display("chain %p", c);
    p = '{'{5,6}}; $display("package %p", p);
    rows[0] = '{v}; $display("row %p", rows[0]);
    q <= '{v}; #1; $display("nonblocking %p", q);
    $display("continuous %p", w); $display("initialized %p %p", qi, bi);
    local_init(v);
  end
endmodule"#
    );
    let sim = simulate(&src, 1_000).expect("legal patterns");
    let msgs: Vec<&str> = sim.output.iter().map(|o| o.message.as_str()).collect();
    assert_eq!(
        msgs,
        [
            "queue '{'{a:1, b:2}}",
            "three '{'{a:1, b:2}, '{a:1, b:2}, '{a:1, b:2}}",
            "nested '{'{a:3, b:4}}",
            "typed '{'{a:1, b:2}}",
            "dynamic '{'{a:1, b:2}}",
            "fixed '{'{a:1, b:2}, '{a:1, b:2}, '{a:1, b:2}}",
            "chain '{'{a:1, b:2}}",
            "package '{'{a:5, b:6}}",
            "row '{'{a:1, b:2}}",
            "nonblocking '{'{a:1, b:2}}",
            "continuous '{'{a:1, b:2}, '{a:1, b:2}, '{a:1, b:2}}",
            "initialized '{'{a:1, b:2}, '{a:3, b:4}, '{a:5, b:6}} '{'h1, 'h2, 'h3}",
            "local '{'{a:1, b:2}}",
        ]
    );
}

/// One struct still needs every member, also as an element of such an array.
#[test]
fn uncovered_members_are_still_rejected() {
    for body in [
        "st v; initial v = '{1};",
        "st v = '{1};",
        "stq q; initial begin q.push_back('{1,2}); q[0] = '{1}; end",
        "stf f; initial f[1] = '{a: 1};",
    ] {
        let src = format!("{TYPES}module t; {body} endmodule");
        assert!(simulate(&src, 10).is_err(), "accepted: {body}");
    }
}

/// A fixed array takes exactly one item per element, also through a typedef.
#[test]
fn wrong_element_counts_are_rejected() {
    for body in [
        "stf f; st v; initial f = '{v};",
        "stf f; st v; initial f = '{v, v};",
        "typedef stf rows_t[2]; rows_t r; st v; initial r[0] = '{v, v};",
    ] {
        let src = format!("{TYPES}module t; {body} endmodule");
        let err = simulate(&src, 10).err().unwrap_or_default();
        assert!(err.contains("has 3"), "{body}: {err:?}");
    }
}

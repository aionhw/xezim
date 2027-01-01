use super::output;

#[test]
fn constrained_cycle_3220() {
    let mut got = output(
        r##"
class item;
    randc bit [2:0] v;
    constraint c {v != 3;}
endclass

module top;
    initial begin
        automatic item o = new;
        repeat (5) begin
            automatic bit [7:0] seen = 0;
            repeat (7) begin
                void'(o.randomize());
                seen[o.v] = 1;
            end
            $display("%0d different values", $countones(seen));
        end
    end
endmodule
"##,
    );
    got.sort();
    assert_eq!(
        got,
        [
            "7 different values",
            "7 different values",
            "7 different values",
            "7 different values",
            "7 different values"
        ]
    );
}

#[test]
fn sparse_integral_relations_3219() {
    let got = output(
        r#"
class pattern;
    rand bit [31:0] a, b;
    constraint c { b == ((a << 8) | (a >> 24)); b == 32'h34567812; }
endclass
class ratio;
    rand bit [31:0] a, b;
    constraint c { b inside {[3:9]}; a/b == 7; a%b == 2; }
endclass
module top;
    initial begin
        automatic pattern x = new;
        automatic ratio y = new;
        if (x.randomize() && x.a == 32'h12345678) $display("rotate");
        if (y.randomize() && y.b >= 3 && y.b <= 9 && y.a == 7*y.b+2) $display("ratio");
    end
endmodule
"#,
    );
    assert_eq!(got, ["rotate", "ratio"]);
}

#[test]
fn joint_distribution_3221() {
    let got = output(
        r#"
class pair;
    rand bit [3:0] s, l;
    constraint c { 5'(s) + l <= 15; l > 0; }
endclass
module top;
    initial begin
        automatic pair p = new;
        automatic int errors = 0, tail = 0;
        repeat (1200) begin
            if (!p.randomize()) errors++;
            if (p.l == 15) tail++;
        end
        if (!errors && tail > 0 && tail < 40) $display("balanced");
    end
endmodule
"#,
    );
    assert_eq!(got, ["balanced"]);
}

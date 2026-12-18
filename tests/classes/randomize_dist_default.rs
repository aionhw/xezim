//! IEEE 1800-2023 §18.5.3: `default :/ w` gives the weight `w` to every value
//! of the expression's type that no other item lists. Values listed only
//! with weight 0 stay excluded. The item was a parse error. Each test draws
//! a few thousand solutions and checks ratios to about four standard
//! deviations.

use xezim::simulate;

fn counts(src: &str) -> Vec<(String, i64)> {
    let sim = simulate(src, 100).expect("simulate failed");
    let mut out = Vec::new();
    for o in &sim.output {
        for tok in o.message.split_whitespace() {
            if let Some((k, v)) = tok.split_once('=')
                && let Ok(n) = v.parse()
            {
                out.push((k.to_string(), n));
            }
        }
    }
    out
}

fn get(c: &[(String, i64)], k: &str) -> i64 {
    c.iter()
        .find(|(n, _)| n == k)
        .unwrap_or_else(|| panic!("missing {k}: {c:?}"))
        .1
}

fn within(c: &[(String, i64)], k: &str, lo: i64, hi: i64) {
    let v = get(c, k);
    assert!((lo..=hi).contains(&v), "{k}={v} outside [{lo}, {hi}]: {c:?}");
}

#[test]
fn the_default_item_weighs_every_unlisted_value() {
    let c = counts(
        r#"
class C;
  rand bit [3:0] x;
  rand bit [3:0] y;
  constraint cx { x dist { 0 := 1, default :/ 1 }; }
  constraint cy { y dist { [0:3] :/ 3, default :/ 1 }; }
endclass
module t;
  initial begin
    C o = new;
    int ok = 1, zero = 0, low = 0;
    repeat (3000) begin
      ok &= o.randomize();
      if (o.x == 0) zero++;
      if (o.y <= 3) low++;
    end
    $display("ok=%0d zero=%0d low=%0d", ok, zero, low);
  end
endmodule
"#,
    );
    assert_eq!(get(&c, "ok"), 1);
    // P(x == 0) = 1/2; P(y <= 3) = 3/4.
    within(&c, "zero", 1390, 1610);
    within(&c, "low", 2155, 2345);
}

#[test]
fn a_value_listed_with_weight_zero_stays_excluded() {
    let c = counts(
        r#"
class C;
  rand bit [2:0] x;
  constraint c { x dist { 5 := 0, [6:7] :/ 0, default :/ 1 }; }
endclass
module t;
  initial begin
    C o = new;
    int ok = 1, bad = 0, low = 0;
    repeat (2000) begin
      ok &= o.randomize();
      if (o.x >= 5) bad++;
      if (o.x == 0) low++;
    end
    $display("ok=%0d bad=%0d low=%0d", ok, bad, low);
  end
endmodule
"#,
    );
    assert_eq!(get(&c, "ok"), 1);
    assert_eq!(get(&c, "bad"), 0);
    // 0..4 equally likely: P(x == 0) = 1/5.
    within(&c, "low", 330, 470);
}

#[test]
fn a_signed_default_covers_the_negative_values() {
    let c = counts(
        r#"
class C;
  rand byte b;
  constraint c { b dist { [0:127] :/ 1, default :/ 1 }; }
endclass
module t;
  initial begin
    C o = new;
    int ok = 1, neg = 0;
    repeat (3000) begin
      ok &= o.randomize();
      if (o.b < 0) neg++;
    end
    $display("ok=%0d neg=%0d", ok, neg);
  end
endmodule
"#,
    );
    assert_eq!(get(&c, "ok"), 1);
    within(&c, "neg", 1390, 1610);
}

#[test]
fn an_inline_default_item_is_applied() {
    let c = counts(
        r#"
class C;
  rand bit [3:0] x;
endclass
module t;
  initial begin
    C o = new;
    int ok = 1, zero = 0, bad = 0;
    repeat (3000) begin
      ok &= o.randomize() with { x dist { 0 := 1, 1 := 0, default :/ 1 }; };
      if (o.x == 0) zero++;
      if (o.x == 1) bad++;
    end
    $display("ok=%0d zero=%0d bad=%0d", ok, zero, bad);
  end
endmodule
"#,
    );
    assert_eq!(get(&c, "ok"), 1);
    assert_eq!(get(&c, "bad"), 0);
    within(&c, "zero", 1390, 1610);
}

#[test]
fn default_covers_unsigned_longint_without_reintroducing_zero_weight_values() {
    let c = counts(r#"
class C;
  rand longint unsigned x;
  constraint c {
    x dist { 0 := 1, 64'hffff_ffff_ffff_ffff := 0, default :/ 1 };
  }
endclass
module t;
  initial begin
    C o = new;
    int ok = 1, zero = 0, bad = 0;
    repeat (2000) begin
      ok &= o.randomize();
      if (o.x == 0) zero++;
      if (&o.x) bad++;
    end
    $display("ok=%0d zero=%0d bad=%0d", ok, zero, bad);
  end
endmodule
"#);
    assert_eq!(get(&c, "ok"), 1);
    assert_eq!(get(&c, "bad"), 0);
    within(&c, "zero", 900, 1100);
}

//! §18.17.5: `rand join` interleaves the sequences of its productions at
//! random, each kept in order; its expression weighs them by the length left
//! (0.0 favours the shortest, 1.0 the longest). The items used to run one
//! after another. §18.17: a recursive production loops; one 100 levels deep
//! stopped after about 20, and one without end now stops with an error.

use xezim::simulate;

fn lines(src: &str) -> Vec<String> {
    let sim = simulate(src, 10_000_000).expect("simulate failed");
    sim.output
        .iter()
        .map(|o| o.message.clone())
        .filter(|m| m.starts_with("n ") || m.contains("recurses deeper"))
        .collect()
}

/// How often each order of `A B` interleaved with `C D` came out, with the
/// `rand join` expression `bias` (none when empty).
fn orders(bias: &str) -> Vec<(String, u32)> {
    let src = format!(
        r#"
module tb;
  string s;
  int seen[string];
  initial begin
    repeat (600) begin
      s = "";
      randsequence (top)
        top : rand join {bias} s1 s2 ;
        s1 : a b ;
        s2 : c d ;
        a : {{ s = {{s, "A"}}; }} ;
        b : {{ s = {{s, "B"}}; }} ;
        c : {{ s = {{s, "C"}}; }} ;
        d : {{ s = {{s, "D"}}; }} ;
      endsequence
      seen[s]++;
    end
    foreach (seen[k]) $display("n %s %0d", k, seen[k]);
  end
endmodule
"#
    );
    lines(&src)
        .iter()
        .map(|l| {
            let mut w = l.split_whitespace().skip(1);
            (w.next().unwrap().to_string(), w.next().unwrap().parse().unwrap())
        })
        .collect()
}

const ALL: [&str; 6] = ["ABCD", "ACBD", "ACDB", "CABD", "CADB", "CDAB"];

#[test]
fn rand_join_produces_every_interleaving_in_order() {
    let got = orders("");
    let names: Vec<&str> = got.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(names, ALL, "{got:?}");
    assert_eq!(got.iter().map(|(_, n)| n).sum::<u32>(), 600);
}

#[test]
fn rand_join_expression_weighs_by_the_length_left() {
    let share = |got: &[(String, u32)], keys: &[&str]| -> u32 {
        got.iter().filter(|(k, _)| keys.contains(&k.as_str())).map(|(_, n)| n).sum()
    };
    // The orders that keep each sequence whole come out half the time with
    // even weights, 2/3 of it when the shorter is favoured, 1/3 when the
    // longer is.
    let apart = ["ABCD", "CDAB"];
    let even = share(&orders("(0.5)"), &apart);
    let short = share(&orders("(0.0)"), &apart);
    let long = share(&orders("(1.0)"), &apart);
    assert!((250..350).contains(&even), "(0.5): {even} of 600");
    assert!((350..450).contains(&short), "(0.0): {short} of 600");
    assert!((150..250).contains(&long), "(1.0): {long} of 600");
}

#[test]
fn a_production_recurses_a_hundred_levels() {
    let src = r#"
module tb;
  int n = 0;
  initial begin
    randsequence (w)
      w : rr ;
      rr : { n++; } nx ;
      nx : if (n < 100) rr else z ;
      z : { } ;
    endsequence
    $display("n %0d", n);
  end
endmodule
"#;
    assert_eq!(lines(src), ["n 100"]);
}

#[test]
fn endless_recursion_stops_with_an_error() {
    let src = r#"
module tb;
  int n = 0;
  initial begin
    randsequence (w) w : a ; a : { n++; } a ; endsequence
    $display("n %0d", n);
  end
endmodule
"#;
    let out = lines(src);
    assert_eq!(out.len(), 2, "{out:?}");
    assert!(out[0].contains("production 'a' recurses deeper than 256 levels"), "{out:?}");
    assert_eq!(out[1], "n 255");
}

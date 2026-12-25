//! IEEE 1800-2023 §19.5.5, §19.5.6: `ignore_bins` and `illegal_bins` with
//! transitions remove the sequences that contain them.
use xezim::simulate;

fn lines(src: &str) -> Vec<String> {
    let sim = simulate(src, 1000).expect("simulate");
    sim.output.iter().map(|o| o.message.clone()).collect()
}

/// The coverage of `cp { <bins> }` after each of the samples.
fn coverage(bins: &str, samples: &[u8]) -> Vec<String> {
    let samples: Vec<String> = samples.iter().map(|s| format!("s({s});")).collect();
    lines(&format!(
        r#"
module top;
  bit [2:0] v;
  covergroup cg; cp: coverpoint v {{ {bins} }} endgroup
  cg g = new;
  task s(bit [2:0] x);
    v = x; g.sample(); $display("%.0f", g.get_inst_coverage());
  endtask
  initial begin {} end
endmodule"#,
        samples.join(" ")
    ))
}

#[test]
fn a_bin_whose_sequences_are_all_ignored_is_not_a_bin() {
    let ignored = "ignore_bins ig = (1=>2);";
    // `t12` is gone; `t01` alone is the coverpoint.
    let bins = format!("bins t01 = (0=>1); bins t12 = (1=>2); {ignored}");
    assert_eq!(coverage(&bins, &[0, 1, 2]), ["0", "100", "100"]);
    // An ignored sequence inside a longer one removes it too.
    let bins = format!("bins a = (0=>1=>2=>3); bins b = (0=>1=>3); {ignored}");
    assert_eq!(coverage(&bins, &[0, 1, 3]), ["0", "0", "100"]);
    // One bin of an array.
    let bins = format!("bins a[] = (0,1=>2,3); {ignored}");
    assert_eq!(
        coverage(&bins, &[0, 2, 1, 3, 1, 2, 0, 3]),
        ["0", "33", "33", "67", "67", "67", "67", "100"]
    );
}

#[test]
fn a_bin_keeps_the_sequences_that_are_not_ignored() {
    // `1=>2` leaves the bin, `0=>2` stays.
    let bins = "bins a = (0,1=>2); ignore_bins ig = (1=>2);";
    assert_eq!(coverage(bins, &[1, 2, 0, 2]), ["0", "0", "0", "100"]);
    // `[*1:3]` keeps `1=>2=>2=>3`, which does not contain `1=>2=>3`.
    let bins = "bins a = (1=>2[*1:3]=>3); ignore_bins ig = (1=>2=>3);";
    assert_eq!(
        coverage(bins, &[1, 2, 3, 1, 2, 2, 3]),
        ["0", "0", "0", "0", "0", "0", "100"]
    );
    // `2[->1]` can be matched without `1=>2`, so nothing is removed.
    let bins = "bins a = (1=>2[->1]); ignore_bins ig = (1=>2);";
    assert_eq!(coverage(bins, &[1, 2]), ["0", "100"]);
}

#[test]
fn an_ignored_value_or_a_guarded_bin_removes_no_sequence() {
    let bins = "bins a = (1=>2); ignore_bins ig = {2};";
    assert_eq!(coverage(bins, &[1, 2]), ["0", "100"]);
    // A guard that never holds.
    let bins = "bins a = (1=>2); bins b = (3=>4); ignore_bins ig = (1=>2) iff (0);";
    assert_eq!(coverage(bins, &[1, 2]), ["0", "50"]);
}

#[test]
fn an_illegal_sequence_is_removed_and_reported() {
    let bins = "bins t01 = (0=>1); bins t12 = (1=>2); illegal_bins bad = (1=>2);";
    let out = coverage(bins, &[0, 1, 2]);
    assert_eq!(out[..2], ["0", "100"]);
    assert!(out[2].contains("llegal"), "{out:?}");
    assert_eq!(out.last().unwrap(), "100");
}

//! §27.4, §6.21: in a generate-for iteration the genvar is a localparam of
//! the block, so a local declared with it in a process, task or function of
//! the block (`bit [k-1:0] a;`, `bit u [k];`, a process-local typedef) has
//! the iteration's width. It was 1 bit wide (and an unpacked dimension
//! `[k]` was empty), while a block-scope variable or a local sized by a
//! localparam of the block was right.
use xezim::simulate;

fn lines(src: &str) -> Vec<String> {
    let mut out: Vec<String> = simulate(src, 100)
        .expect("simulate")
        .output
        .iter()
        .map(|l| l.message.clone())
        .filter(|m| m.starts_with("T|"))
        .collect();
    out.sort();
    out
}

#[test]
fn genvar_sized_locals_take_the_iteration_width() {
    let out = lines(
        r#"
module top;
  for (genvar k = 3; k <= 4; k++) begin : g
    localparam int K = k;
    logic [k-1:0] modvar;
    typedef logic [k-1:0] gt_t;
    function automatic int fw();
      bit [k-1:0] x;
      x = '1;
      return $bits(x);
    endfunction
    task automatic tw(output int n);
      logic [2*k:0] y;
      y = '1;
      n = $bits(y);
    endtask
    initial begin
      int tn;
      bit [k-1:0] a;
      bit [K-1:0] b;
      bit u [k];
      typedef bit [k:0] lt_t;
      lt_t c;
      gt_t d;
      logic [k-1:0][1:0] e;
      bit [k-1:0] f = k;
      begin : inner
        bit [k+1:0] h;
        a = '1;
        tw(tn);
        $display("T|k=%0d a=%0d/%b b=%0d m=%0d u=%0d c=%0d d=%0d e=%0d f=%0d h=%0d fw=%0d tw=%0d",
          k, $bits(a), a, $bits(b), $bits(modvar), $size(u), $bits(c), $bits(d), $bits(e), f,
          $bits(h), fw(), tn);
      end
    end
    final begin
      bit [k-1:0] fz;
      fz = '1;
      $display("T|final k=%0d fz=%b", k, fz);
    end
  end
endmodule
"#,
    );
    assert_eq!(
        out,
        [
            "T|final k=3 fz=111",
            "T|final k=4 fz=1111",
            "T|k=3 a=3/111 b=3 m=3 u=3 c=4 d=3 e=6 f=3 h=5 fw=3 tw=7",
            "T|k=4 a=4/1111 b=4 m=4 u=4 c=5 d=4 e=8 f=4 h=6 fw=4 tw=9",
        ],
        "{out:#?}"
    );
}

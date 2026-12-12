//! §6.20.2, §11.4.12, §6.19: an enum member of a package (or `$unit`) enum
//! whose value concatenates a typed parameter reads the parameter at its
//! declared width. `{16'h6e5d, F0}` of `parameter logic [15:0] F0` was 48
//! bits wide, so the enum was rejected as too large for its 32-bit base
//! (the shape of OpenTitan's lc_ctrl state encoding). A module-scope enum
//! was already right.
use xezim::simulate;

fn lines(src: &str) -> Vec<String> {
    simulate(src, 100)
        .expect("simulate")
        .output
        .iter()
        .map(|l| l.message.clone())
        .filter(|m| m.starts_with("T|"))
        .collect()
}

#[test]
fn package_enum_concatenates_typed_parameters_at_their_width() {
    let out = lines(
        r#"
parameter logic [7:0] UF = 8'hc3;
typedef enum logic [15:0] { UX = {8'h5a, UF} } ue_t;
package pk;
  parameter logic [15:0] F0 = 16'hf97d;
  localparam logic [15:0] F1 = 16'h1234;
  parameter U0 = 16'habcd;
  localparam byte B0 = 8'h12;
  localparam bit [3:0] N0 = 4'ha;
  localparam int I0 = 7;
  typedef enum logic [31:0] {
    A = {16'h6e5d, F0},
    B = {16'h6e5d, F1},
    C = {16'h6e5d, U0},
    D = {B0, N0, N0, 8'h00},
    E = {2{F1}},
    H = F0 + I0
  } e_t;
  typedef logic [$bits({F0, N0})-1:0] w_t;
endpackage
module top;
  import pk::*;
  e_t e;
  initial begin
    e = C;
    $display("T|A=%h B=%h C=%h D=%h E=%h H=%h", A, B, C, D, E, H);
    $display("T|w=%0d e=%h UX=%h q=%h", $bits(w_t), e, UX, pk::A);
  end
endmodule
"#,
    );
    assert_eq!(
        out,
        [
            "T|A=6e5df97d B=6e5d1234 C=6e5dabcd D=0012aa00 E=12341234 H=0000f984",
            "T|w=20 e=6e5dabcd UX=5ac3 q=6e5df97d",
        ],
        "{out:#?}"
    );
}

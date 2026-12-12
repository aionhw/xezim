//! §20.6.2, §11.4.12, §7.2, §7.4.5, §7.4.6: `$bits` in a submodule's
//! localparam of a concatenation of members of a struct-typed port
//! (`$bits({r_i.fips, r_i.bus})`), of an element or part-select of a packed
//! member (`k_i.key[0]`, `r_i.bus[7:0]`) and of a member of an array element
//! (`r_a[1].bus`) is the width of those bits. It was 0, so a vector sized by
//! it was 2 bits wide and its value x (shapes reduced from OpenTitan).
//! `$bits(r_i.bus)` and `$bits(r_i)` were already right.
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
fn bits_of_struct_port_member_selects_in_a_child() {
    let out = lines(
        r#"
package p;
  parameter int WideW = 16;
  typedef struct packed { logic ack; logic fips; logic [31:0] bus; } rsp_t;
  typedef struct packed { logic valid; logic [1:0][WideW-1:0] key; logic [3:0][1:0][2:0] cube; } wide_t;
endpackage
module m (input p::rsp_t r_i, input p::wide_t k_i, input p::rsp_t r_a [2], output logic [31:0] o);
  localparam int W1 = $bits({r_i.fips, r_i.bus});
  localparam int W2 = $bits({r_i.fips, r_i.bus, 3'b0});
  localparam int W3 = $bits({2{r_i.bus}});
  localparam int W4 = $bits({r_i.ack, {r_i.fips, r_i.bus}});
  localparam int K0 = $bits(k_i.key[0]);
  localparam int KS = $bits(k_i.key[1:0]);
  localparam int C0 = $bits(k_i.cube[2]);
  localparam int C1 = $bits(k_i.cube[2][1]);
  localparam int B0 = $bits(r_i.bus[3]);
  localparam int B8 = $bits(r_i.bus[7:0]);
  localparam int A9 = $bits(r_a[1].bus);
  logic [W1-1:0] d;
  assign d = {r_i.fips, r_i.bus};
  assign o = d[31:0];
  initial #1 $display("T|W1=%0d W2=%0d W3=%0d W4=%0d K0=%0d KS=%0d C0=%0d C1=%0d B0=%0d B8=%0d A9=%0d",
                      W1, W2, W3, W4, K0, KS, C0, C1, B0, B8, A9);
  initial #1 $display("T|d=%0d/%h o=%h", $bits(d), d, o);
  initial assert (K0 inside {16, 32}) else $display("T|key width check failed");
endmodule
module top;
  p::rsp_t r; p::wide_t k; p::rsp_t ra [2]; logic [31:0] o;
  m u(.r_i(r), .k_i(k), .r_a(ra), .o(o));
  initial begin r = '{ack:1, fips:1, bus:32'hdeadbeef}; k = '0; end
endmodule
"#,
    );
    assert_eq!(
        out,
        [
            "T|W1=33 W2=36 W3=64 W4=34 K0=16 KS=32 C0=6 C1=3 B0=1 B8=8 A9=32",
            "T|d=33/1deadbeef o=deadbeef",
        ],
        "{out:#?}"
    );
}

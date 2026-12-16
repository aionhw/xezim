//! IEEE 1800-2023 §8.25.4. A class-scoped typedef accessed through a type
//! parameter must resolve under the concrete specialization and dispatch
//! the static method the typedef's target declares.

use std::process::Command;

fn xezim() -> String {
    env!("CARGO_BIN_EXE_xezim").to_string()
}

#[test]
fn type_param_type_id_create_constructs_concrete_class() {
    let src = r#"
class packet_base;
  function new(string name = ""); endfunction
  virtual function string get_type_name();
    return "packet_base";
  endfunction
endclass

class constructor_proxy #(type C = packet_base);
  static function C create(string name);
    C obj = new(name);
    return obj;
  endfunction
endclass

class axi_packet extends packet_base;
  typedef constructor_proxy #(axi_packet) type_id;
  string label;
  function new(string name = "");
    super.new(name);
    label = name;
  endfunction
  virtual function string get_type_name();
    return {"axi_packet:", label};
  endfunction
endclass

class predictor #(type BUSTYPE = int) extends packet_base;
  static function string type_name();
    static string m_type_name;
    if (m_type_name == "") begin
      BUSTYPE t;
      t = BUSTYPE::type_id::create("t");
      m_type_name = {"predictor #(", t.get_type_name(), ")"};
    end
    return m_type_name;
  endfunction
  virtual function string get_type_name();
    return type_name();
  endfunction
  function new(string name = "");
    super.new(name);
  endfunction
endclass

module top;
  initial begin
    predictor #(axi_packet) p;
    p = new("p");
    if (p.get_type_name() == "predictor #(axi_packet:t)")
      $display("TAG_PASS");
    else
      $display("TAG_FAIL got=[%s]", p.get_type_name());
  end
endmodule
"#;

    let tmp = std::env::temp_dir().join("xezim_typeparam_typeid_create.sv");
    std::fs::write(&tmp, src).unwrap();

    let output = Command::new(xezim())
        .arg("--simulate")
        .arg("-s")
        .arg("top")
        .arg(tmp.to_str().unwrap())
        .output()
        .expect("Failed to execute xezim");

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let combined = format!("{stdout}\n{stderr}");

    assert!(
        !combined.contains("Parse errors"),
        "Parse error:\n{combined}"
    );
    assert!(
        !combined.contains("Simulation error"),
        "Simulation error:\n{combined}"
    );
    assert!(
        combined.contains("TAG_PASS"),
        "Type-parameter type_id::create did not construct the concrete class.\nOutput:\n{combined}"
    );
}

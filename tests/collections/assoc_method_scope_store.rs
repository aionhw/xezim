//! §7.8 / §13.4: a compiled module function, task or class method stores
//! through an associative array owned by the module/interface/$unit scope.
//! The method compiler must share the elaborated associative-array table so
//! these stores are recognized as associative targets after compilation.
use std::process::Command;

const DESIGN: &str = r#"
module top;
  logic [7:0] mem [int];
  int count [string];
  int seen [int];
  int class_seen [int];

  function automatic void write(int addr, logic [7:0] data);
    mem[addr] = data;
  endfunction

  function automatic void set(string key, int value);
    count[key] = value;
  endfunction

  task automatic mark(int addr);
    seen[addr] = 1;
  endtask

  class driver;
    function void write(int addr, logic [7:0] data);
      mem[addr] = data;
    endfunction

    task automatic mark(int addr);
      class_seen[addr] = 1;
    endtask
  endclass

  driver d = new;

  initial begin
    for (int i = 0; i < 100; i++) begin
      write(i, 8'(i));
      set($sformatf("k%0d", i), i);
      mark(i);
      d.mark(i);
    end
    $display("function: %0d %0d, task: %0d, class task: %0d", mem.num(), count.num(), seen.num(), class_seen.num());
    for (int i = 100; i < 200; i++) d.write(i, 8'(i));
    $display("method: %0d, mem[199]: %h", mem.num(), mem.exists(199) ? mem[199] : 8'hxx);
  end
endmodule
"#;

fn run(compile: &str) -> String {
    static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "xezim_assoc_method_store_{}_{}",
        std::process::id(),
        SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temporary directory");
    let path = dir.join("design.sv");
    std::fs::write(&path, DESIGN).expect("write design");

    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args([
            "--simulate",
            "-s",
            "top",
            path.to_str().unwrap(),
            "--no-cache",
        ])
        .env("XEZIM_COMPILE_METHODS", compile)
        .env("XEZIM_METHOD_TIER", "0")
        .env_remove("XEZIM_METHOD_CACHE")
        .output()
        .expect("run xezim");
    let _ = std::fs::remove_dir_all(&dir);

    let mut text = String::from_utf8_lossy(&out.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success(), "simulation failed:\n{text}");
    text
}

#[test]
fn compiled_method_stores_in_scope_associative_arrays() {
    for compile in ["0", "1"] {
        let log = run(compile);
        let lines: Vec<&str> = log
            .lines()
            .filter(|line| line.starts_with("function:") || line.starts_with("method:"))
            .collect();
        assert_eq!(
            lines,
            [
                "function: 100 100, task: 100, class task: 100",
                "method: 200, mem[199]: c7"
            ],
            "XEZIM_COMPILE_METHODS={compile}"
        );
    }
}

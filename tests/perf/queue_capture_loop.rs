//! #1699: a write-data capture loop in the idiom of a memory BFM — a queue of
//! packed structs whose head element takes member writes and decrements, a
//! `for` whose loop variable starts at a run-time value, and byte merges
//! through indexed part-select writes into a task local — compiles instead of
//! running the whole capture loop in the interpreter (§7.10, §11.4.2,
//! §11.5.1, §12.7.1). The flat-array twin of the same work is the reference:
//! both arms must leave the same memory image.

const CAPTURE: &str = r#"
module capture;

  localparam int NCYC     = 400;

  localparam int PLATE_WORDS = 65536;

  typedef struct packed {
    longint unsigned sheet_no;  // byte address of the write cursor
    int               drips;    // bytes still to write for this job
    int               passes;   // 64-bit beats still to consume
  } PressJob;


  PressJob          job_q  [$];   // accepted write jobs
  PressJob          done_q [$];   // completed write jobs
  logic [63:0]      ink_q  [$];   // 64-bit write-data beats
  bit [63:0]        plate_store [longint unsigned];  // the "dram" (assoc)

  PressJob          press_job;    // continuously assigned request shadow
  logic             hot_req_vld, hot_req_vld_d;
  logic [63:0]      hot_req_addr;
  int               hot_req_bcnt;
  logic [3:0]       hot_vld, hot_vld_d;
  logic [255:0]     hot_wdata;
  logic             hot_rst_l;
  logic             clk_hot;
  int               hot_beats, hot_jobs_done;


  function bit [63:0] read_plate (input longint unsigned sheet_no) ;
    bit [63:0] tmp ;

    tmp = plate_store [sheet_no >> 3] ;

    return tmp ;
  endfunction

  function void write_plate (input longint unsigned sheet_no, input bit [63:0] data) ;
    plate_store [sheet_no >> 3] = data ;
  endfunction

  task automatic capture_ink_beat (input int lane_idx) ;
    bit [63:0]        tmp ;
    bit [63:0]        wdata ;
    longint unsigned  address ;

    if ((job_q.size () > 0) && (ink_q.size () > 0)) begin
      address = job_q [0].sheet_no ;

      tmp    = read_plate (address) ;
      wdata  = ink_q [0] ;
      void'(ink_q.pop_front ()) ;
      hot_beats = hot_beats + 1 ;

      for (int i = (job_q [0].sheet_no [2:0]) ; i < 8 ; i++) begin
        if (job_q [0].drips > 0) begin
          tmp [(i*8)+:8] = wdata [(i*8)+:8] ;
          job_q [0].sheet_no = job_q [0].sheet_no + 1 ;
          job_q [0].drips-- ;
        end
      end

      write_plate (address, tmp) ;

      if ($test$plusargs ("enable_press_debug")) begin
        $display ("PRESS_DEBUG: WRITE sheet=%0x data=%0x lane=%0d at %0t",
                  address >> 3, tmp, lane_idx, $time) ;
      end

      if (job_q [0].passes > 0)
        job_q [0].passes-- ;

      if (job_q [0].passes == 0) begin
        done_q.push_back (job_q.pop_front ()) ;
        hot_jobs_done = hot_jobs_done + 1 ;
      end
    end
  endtask

  assign press_job.sheet_no = hot_req_addr ;
  assign press_job.drips    = hot_req_bcnt ;
  assign press_job.passes   = (hot_req_addr [2:0] + hot_req_bcnt - 1 + 8) >> 3 ;

  always @(posedge clk_hot) begin
    hot_req_vld_d <= hot_req_vld ;

    if ((hot_rst_l === 1'b1) && hot_req_vld_d) begin
      job_q.push_back (press_job) ;
    end
  end

  always @(posedge clk_hot) begin
    hot_vld_d <= hot_vld ;

    for (int i = 0 ; i <= 3 ; i++) begin
      if ((hot_rst_l === 1'b1) && hot_vld_d [i]) begin
        ink_q.push_back (hot_wdata [(64*i)+:64]) ;
      end
    end
    for (int i = 0 ; i <= 3 ; i++) begin
      capture_ink_beat (i) ;
    end
  end


  localparam int TWN_JOBS = 64;
  localparam int TWN_INKS = 64;

  longint unsigned twn_sheet  [0:TWN_JOBS-1];
  int              twn_drips  [0:TWN_JOBS-1];
  int              twn_passes [0:TWN_JOBS-1];
  int              twn_jhead, twn_jtail, twn_jcnt;
  bit [63:0]       twn_ink    [0:TWN_INKS-1];
  int              twn_ihead, twn_itail, twn_icnt;
  bit [63:0]       twn_plate  [0:PLATE_WORDS-1];

  logic            twn_req_vld, twn_req_vld_d;
  logic [63:0]     twn_req_addr;
  int              twn_req_bcnt;
  logic [3:0]      twn_vld, twn_vld_d;
  logic [255:0]    twn_wdata;
  logic            twn_rst_l;
  logic            clk_twn;

  bit [63:0]       twn_tmp, twn_wd, twn_mask;
  longint unsigned twn_addr;
  int              twn_i, twn_ln, twn_lane;
  int              twn_beats, twn_jobs_done;

  always @(posedge clk_twn) begin
    twn_req_vld_d <= twn_req_vld ;

    if ((twn_rst_l === 1'b1) && twn_req_vld_d) begin
      twn_sheet  [twn_jtail] = twn_req_addr ;
      twn_drips  [twn_jtail] = twn_req_bcnt ;
      twn_passes [twn_jtail] = (twn_req_addr [2:0] + twn_req_bcnt - 1 + 8) >> 3 ;
      twn_jtail  = (twn_jtail == TWN_JOBS-1) ? 0 : twn_jtail + 1 ;
      twn_jcnt   = twn_jcnt + 1 ;
    end
  end

  always @(posedge clk_twn) begin
    twn_vld_d <= twn_vld ;

    for (twn_lane = 0 ; twn_lane <= 3 ; twn_lane = twn_lane + 1) begin
      if ((twn_rst_l === 1'b1) && twn_vld_d [twn_lane]) begin
        twn_ink  [twn_itail] = twn_wdata [(64*twn_lane)+:64] ;
        twn_itail = (twn_itail == TWN_INKS-1) ? 0 : twn_itail + 1 ;
        twn_icnt  = twn_icnt + 1 ;
      end
    end

    for (twn_ln = 0 ; twn_ln <= 3 ; twn_ln = twn_ln + 1) begin
      if ((twn_jcnt > 0) && (twn_icnt > 0)) begin
        twn_addr = twn_sheet [twn_jhead] ;
        twn_tmp  = twn_plate [twn_addr >> 3] ;
        twn_wd   = twn_ink   [twn_ihead] ;
        twn_ihead = (twn_ihead == TWN_INKS-1) ? 0 : twn_ihead + 1 ;
        twn_icnt  = twn_icnt - 1 ;
        twn_beats = twn_beats + 1 ;

        for (twn_i = twn_addr [2:0] ; twn_i < 8 ; twn_i = twn_i + 1) begin
          if (twn_drips [twn_jhead] > 0) begin
            twn_mask = 64'hFF << (twn_i * 8) ;
            twn_tmp  = (twn_tmp & (~twn_mask)) | (twn_wd & twn_mask) ;
            twn_sheet [twn_jhead] = twn_sheet [twn_jhead] + 1 ;
            twn_drips [twn_jhead] = twn_drips [twn_jhead] - 1 ;
          end
        end

        twn_plate [twn_addr >> 3] = twn_tmp ;

        twn_passes [twn_jhead] = twn_passes [twn_jhead] - 1 ;
        if (twn_passes [twn_jhead] == 0) begin
          twn_jhead = (twn_jhead == TWN_JOBS-1) ? 0 : twn_jhead + 1 ;
          twn_jcnt  = twn_jcnt - 1 ;
          twn_jobs_done = twn_jobs_done + 1 ;
        end
      end
    end
  end

  initial begin
    longint unsigned lcg;
    int c, sw, failures;
    bit [63:0] twn_chk, twn_sum, hot_chk, hot_sum;
    twn_rst_l = 0; twn_req_vld = 0; twn_vld = 0; twn_wdata = '0; twn_req_addr = '0; twn_req_bcnt = 0;
    hot_rst_l = 0; hot_req_vld = 0; hot_vld = 0; hot_wdata = '0; hot_req_addr = '0; hot_req_bcnt = 0;
    for (c = 0; c < 8; c = c + 1) begin
      #5 clk_twn = 1; clk_hot = 1; #5 clk_twn = 0; clk_hot = 0;
    end
    twn_rst_l = 1; hot_rst_l = 1;
    lcg = 64'h243F6A8885A308D3;
    for (c = 0; c < NCYC + 600; c = c + 1) begin
      if (c < NCYC) lcg = lcg * 64'd6364136223846793005 + 64'd1442695040888963407;
      twn_req_vld  = (c < NCYC) && (c % 4 == 0);
      twn_req_addr = (lcg >> 13) & 64'h0007FFF8;
      twn_req_bcnt = (((c >> 2) % 2) == 0) ? 24 : 40;
      twn_vld      = 4'b0001 << (c % 4);
      twn_wdata    = {lcg, ~lcg, lcg ^ 64'hF00DBABE, ~(lcg ^ 64'hF00DBABE)};
      hot_req_vld  = twn_req_vld;
      hot_req_addr = twn_req_addr;
      hot_req_bcnt = twn_req_bcnt;
      hot_vld      = twn_vld;
      hot_wdata    = twn_wdata;
      #5 clk_twn = 1; clk_hot = 1; #5 clk_twn = 0; clk_hot = 0;
    end
    twn_chk = 0; twn_sum = 0; hot_chk = 0; hot_sum = 0;
    for (sw = 0; sw < PLATE_WORDS; sw = sw + 1) begin
      twn_chk ^= twn_plate[sw]; twn_sum += twn_plate[sw];
      hot_chk ^= plate_store[sw]; hot_sum += plate_store[sw];
    end
    $display("twin %h %h %0d %0d", twn_chk, twn_sum, twn_beats, twn_jobs_done);
    $display("hot  %h %h %0d %0d", hot_chk, hot_sum, hot_beats, hot_jobs_done);
    if (hot_chk == twn_chk && hot_sum == twn_sum && hot_beats == twn_beats
        && hot_jobs_done == twn_jobs_done && hot_beats > 0)
      $display("TEST_PASS");
    else
      $display("TEST_FAIL");
    $finish;
  end
endmodule
"#;

#[test]
fn queue_capture_loop_compiles_and_matches_its_twin() {
    let dir = std::env::temp_dir().join(format!("xezim_capture_1699_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("capture.sv");
    std::fs::write(&path, CAPTURE).unwrap();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--no-cache", "-s", "capture"])
        .arg(&path)
        .env("XEZIM_FALLBACK_SITES", "1")
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.status.success(), "{text}");
    assert!(
        text.lines()
            .any(|l| l == "twin 0efbe2c991cd8e95 16964e766da9d2fd 400 100"),
        "{text}"
    );
    assert!(
        text.lines()
            .any(|l| l == "hot  0efbe2c991cd8e95 16964e766da9d2fd 400 100"),
        "{text}"
    );
    assert!(text.lines().any(|l| l == "TEST_PASS"), "{text}");
    for reason in [
        "reason=For_init_vardecl",
        "reason=dynamic_collection_elem",
        "reason=blocking_target_collection",
        "reason=blocking_frame_target",
        "reason=Expr_PreDecr",
    ] {
        assert!(!text.contains(reason), "{reason}:\n{text}");
    }
}

//! VPI calls from a thread other than the simulator's, made while the
//! simulator waits in a VPI routine for that thread, as cocotb's `bridge`
//! does. They reach the design as calls from the routine itself do (§38).

use std::path::Path;
use std::process::Command;

const C: &str = r#"
#include <pthread.h>
#include <string.h>
#include "vpi_user.h"

enum { THREADS = 4, ROUNDS = 5000 };
static vpiHandle a, b, removed;
static int changes, removed_ran, bad;

static int get(vpiHandle h) {
    s_vpi_value v;
    memset(&v, 0, sizeof v);
    v.format = vpiIntVal;
    vpi_get_value(h, &v);
    return v.format == vpiIntVal ? (int)v.value.integer : -1;
}

static unsigned now(void) {
    s_vpi_time t = {vpiSimTime, 0, 0, 0.0};
    vpi_get_time(NULL, &t);
    return t.low;
}

static vpiHandle after(unsigned delay, PLI_INT32 (*rtn)(p_cb_data)) {
    s_vpi_time t = {vpiSimTime, 0, delay, 0.0};
    s_cb_data cb;
    memset(&cb, 0, sizeof cb);
    cb.reason = cbAfterDelay;
    cb.cb_rtn = rtn;
    cb.time = &t;
    return vpi_register_cb(&cb);
}

static PLI_INT32 on_change(p_cb_data cb) {
    (void)cb;
    changes++;
    return 0;
}

static PLI_INT32 on_removed(p_cb_data cb) {
    (void)cb;
    removed_ran = 1;
    return 0;
}

static PLI_INT32 on_late(p_cb_data cb) {
    (void)cb;
    vpi_printf("T|late t=%u b=%d changed=%d removed_ran=%d\n", now(), get(b), changes > 0, removed_ran);
    return 0;
}

static void *other(void *p) {
    s_vpi_value v;
    (void)p;
    vpi_printf("T|other t=%u a=%d\n", now(), get(a));
    v.format = vpiIntVal;
    v.value.integer = 7;
    vpi_put_value(b, &v, NULL, vpiNoDelay);
    vpi_printf("T|other b=%d\n", get(b));
    vpi_printf("T|other remove=%d\n", (int)vpi_remove_cb(removed));
    after(5, on_late);
    return NULL;
}

static void *reader(void *p) {
    int i, n = 0;
    (void)p;
    for (i = 0; i < ROUNDS; i++) n += get(a) != 90 || now() != 25;
    if (n) __atomic_add_fetch(&bad, n, __ATOMIC_SEQ_CST);
    return NULL;
}

static PLI_INT32 at25(p_cb_data cb) {
    pthread_t th[THREADS];
    s_vpi_value v;
    s_cb_data d;
    int i;
    (void)cb;
    a = vpi_handle_by_name("top.a", NULL);
    b = vpi_handle_by_name("top.b", NULL);
    memset(&d, 0, sizeof d);
    v.format = vpiIntVal;
    d.reason = cbValueChange;
    d.cb_rtn = on_change;
    d.obj = b;
    d.value = &v;
    vpi_register_cb(&d);
    removed = after(1, on_removed);

    pthread_create(&th[0], NULL, other, NULL);
    pthread_join(th[0], NULL);
    vpi_printf("T|simulator b=%d changed=%d\n", get(b), changes > 0);

    for (i = 0; i < THREADS; i++) pthread_create(&th[i], NULL, reader, NULL);
    reader(NULL);
    for (i = 0; i < THREADS; i++) pthread_join(th[i], NULL);
    vpi_printf("T|together bad=%d\n", bad);
    return 0;
}

static void boot(void) { after(25, at25); }
void (*vlog_startup_routines[])(void) = {boot, 0};
"#;

const SV: &str = r#"
module top;
  logic [7:0] a = 8'h5a;
  logic [7:0] b = 8'h00;
  initial #40 $display("T|design b=%0d", b);
endmodule
"#;

/// Time, reads, writes, callback registration and removal work from another
/// thread, and calls from several threads at once do not disturb each other.
#[test]
fn vpi_calls_from_another_thread_reach_the_waiting_simulator() {
    let dir = std::env::temp_dir().join(format!("xezim_vpithr_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("t.c"), C).unwrap();
    std::fs::write(dir.join("top.sv"), SV).unwrap();
    let include = Path::new(env!("CARGO_MANIFEST_DIR")).join("include");
    let built = Command::new(std::env::var_os("CC").unwrap_or_else(|| "clang".into()))
        .args(["-shared", "-fPIC", "-Wall", "-pthread", "-I"])
        .arg(&include)
        .args(["t.c", "-o", "t.so"])
        .current_dir(&dir)
        .status()
        .expect("failed to launch cc");
    assert!(built.success());
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .arg("--vpi-lib")
        .arg(dir.join("t.so"))
        .args(["--no-cache", "-s", "top", "top.sv"])
        .current_dir(&dir)
        .output()
        .expect("failed to run xezim");
    let _ = std::fs::remove_dir_all(&dir);
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.status.success(), "{text}");
    assert!(!text.contains("no active simulator"), "{text}");
    let got: Vec<&str> = text.lines().filter(|l| l.starts_with("T|")).collect();
    let want = vec![
        "T|other t=25 a=90",
        "T|other b=7",
        "T|other remove=1",
        "T|simulator b=7 changed=0",
        "T|together bad=0",
        "T|late t=30 b=7 changed=1 removed_ran=0",
        "T|design b=7",
    ];
    assert_eq!(got, want, "{text}");
}

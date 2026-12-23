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
static vpiHandle a, b, removed, maturing, late, timer_scope;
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

static PLI_INT32 on_read_only_error(p_cb_data cb) {
    (void)cb;
    vpi_printf("T|read-only worker error callback=%d\n", vpi_chk_error(NULL) == vpiError);
    return 0;
}

static vpiHandle register_timer(int reason, vpiHandle obj, p_vpi_time time, const char *label);

static void *register_in_read_only(void *p) {
    (void)p;
    s_cb_data d;
    memset(&d, 0, sizeof d);
    d.reason = cbPLIError;
    d.cb_rtn = on_read_only_error;
    vpiHandle error = vpi_register_cb(&d);
    vpiHandle refused = after(0, on_removed);
    vpi_printf("T|read-only zero delay refused=%d\n", refused == NULL);
    if (refused)
        vpi_remove_cb(refused);
    if (error)
        vpi_remove_cb(error);
    s_vpi_time delay = {vpiSimTime, 0, 1, 0.0};
    s_vpi_value value = {.format = vpiIntVal, .value.integer = 19};
    vpiHandle put = vpi_put_value(b, &value, &delay, vpiTransportDelay | vpiReturnEvent);
    vpi_printf("T|read-only delayed put refused=%d\n", put == NULL && vpi_chk_error(NULL) == vpiError);
    if (put)
        vpi_put_value(put, NULL, NULL, vpiCancelEvent);
    register_timer(cbReadOnlySynch, NULL, NULL, "read-only-same-slot");
    return NULL;
}

static void *register_at_start(void *p) {
    (void)p;
    s_vpi_time time = {vpiSimTime, 0, now(), 0.0};
    register_timer(cbAtStartOfSimTime, NULL, &time, "start-same-slot");
    return NULL;
}

static PLI_INT32 timer(p_cb_data cb) {
    const char *label = (const char *)cb->user_data;
    if (cb->time && cb->time->type == vpiScaledRealTime)
        vpi_printf("T|timer %s t=%u scaled=%0.3f\n", label, now(), cb->time->real);
    else
        vpi_printf("T|timer %s t=%u\n", label, now());
    if (strcmp(label, "read-only") == 0 || strcmp(label, "start") == 0) {
        pthread_t worker;
        void *(*registration)(void *) = cb->reason == cbReadOnlySynch
            ? register_in_read_only : register_at_start;
        if (pthread_create(&worker, NULL, registration, NULL) == 0)
            pthread_join(worker, NULL);
    }
    if (cb->reason == cbEndOfSimulation)
        vpi_free_object(timer_scope);
    return 0;
}

static vpiHandle register_timer(int reason, vpiHandle obj, p_vpi_time time, const char *label) {
    s_cb_data d;
    memset(&d, 0, sizeof d);
    d.reason = reason;
    d.obj = obj;
    d.time = time;
    d.cb_rtn = timer;
    d.user_data = (PLI_BYTE8 *)label;
    return vpi_register_cb(&d);
}

static void *inspect_matured(void *p) {
    (void)p;
    s_vpi_time t = {vpiSimTime, 0, 0, 0.0};
    vpi_get_time(maturing, &t);
    vpi_printf("T|other matured pending=%d time=%u\n", vpi_get(vpiScheduled, maturing), t.low);
    vpi_free_object(maturing);
    s_cb_data info;
    memset(&info, 0, sizeof info);
    int live = vpi_get_cb_info(late, &info);
    vpi_printf("T|other running callback=%d\n",
               live && info.reason == cbAfterDelay && info.time && info.time->low == 5);
    s_vpi_time here = {vpiSimTime, 0, now(), 0.0};
    vpiHandle refused = register_timer(cbAtStartOfSimTime, NULL, &here, "late-start");
    vpi_printf("T|started slot refused=%d\n", refused == NULL);
    if (refused)
        vpi_remove_cb(refused);
    register_timer(cbAtEndOfSimTime, NULL, &here, "end-same-slot");
    return NULL;
}

static PLI_INT32 on_late(p_cb_data cb) {
    pthread_t worker;
    (void)cb;
    if (pthread_create(&worker, NULL, inspect_matured, NULL) == 0)
        pthread_join(worker, NULL);
    vpi_printf("T|late t=%u b=%d changed=%d removed_ran=%d\n", now(), get(b), changes > 0, removed_ran);
    return 0;
}

static void *other(void *p) {
    const s_vpi_vlog_info *owner = p;
    s_vpi_vlog_info worker = {0};
    s_vpi_value v;
    s_vpi_time delay = {vpiSimTime, 0, 2, 0.0};
    s_vpi_time due = {vpiSimTime, 0, 0, 0.0};
    s_cb_data info;
    vpi_printf("T|other t=%u a=%d\n", now(), get(a));
    // §38.16. A bridge also needs a usable, zero-padded binary string.
    s_vpi_value bits = {.format = vpiBinStrVal};
    vpi_get_value(a, &bits);
    vpi_printf("T|other binary=%s\n",
               bits.format == vpiBinStrVal && bits.value.str ? bits.value.str : "missing");
    v.format = vpiIntVal;
    v.value.integer = 7;
    vpi_put_value(b, &v, NULL, vpiNoDelay);
    vpi_printf("T|other b=%d\n", get(b));
    vpiHandle top = vpi_handle_by_name("top", NULL);
    int has_args = vpi_get_vlog_info(&worker);
    vpi_printf("T|other metadata argv=%d net=%d\n",
               has_args && worker.argc > 0 && worker.argc == owner->argc
                   && worker.argv == owner->argv && strcmp(worker.product, "xezim") == 0,
               vpi_get(vpiDefNetType, top) == vpiWire);
    timer_scope = top;
    vpiHandle words = vpi_handle_by_name("words", top);
    vpiHandle word = vpi_handle_by_index(words, 1);
    int before = get(word);
    v.value.integer = 33;
    vpi_put_value(word, &v, NULL, vpiNoDelay);
    vpi_printf("T|other array %d -> %d\n", before, get(word));
    vpi_printf("T|other scale module=%d/%d design=%d/%d\n",
               vpi_get(vpiTimeUnit, top), vpi_get(vpiTimePrecision, top),
               vpi_get(vpiTimeUnit, NULL), vpi_get(vpiTimePrecision, NULL));
    vpiHandle replaced = vpi_put_value(word, &v, &delay, vpiPureTransportDelay | vpiReturnEvent);
    maturing = vpi_put_value(word, &v, &delay, vpiInertialDelay | vpiReturnEvent);
    vpi_get_time(replaced, &due);
    vpi_printf("T|other replaced pending=%d time=%u\n", vpi_get(vpiScheduled, replaced), due.low);
    vpi_free_object(replaced);
    s_vpi_time absolute = {vpiScaledRealTime, 0, 0, 0.029};
    s_vpi_time relative = {vpiScaledRealTime, 0, 0, 0.003};
    register_timer(cbReadWriteSynch, NULL, NULL, "same-slot-rw");
    register_timer(cbNextSimTime, NULL, NULL, "next");
    register_timer(cbReadOnlySynch, top, &relative, "read-only");
    register_timer(cbAtStartOfSimTime, top, &absolute, "start");
    register_timer(cbAtEndOfSimTime, top, &absolute, "end");
    register_timer(cbEndOfSimulation, NULL, NULL, "finish");
    vpi_free_object(word);
    vpi_free_object(words);
    vpiHandle pending = vpi_put_value(b, &v, &delay, vpiTransportDelay | vpiReturnEvent);
    vpi_get_time(pending, &due);
    vpi_printf("T|other pending=%d due=%u\n", vpi_get(vpiScheduled, pending), due.low);
    vpi_put_value(pending, NULL, NULL, vpiCancelEvent);
    memset(&info, 0, sizeof info);
    int has_info = vpi_get_cb_info(removed, &info);
    vpi_printf("T|other callback=%d\n",
               has_info && info.reason == cbAfterDelay && info.time && info.time->low == 1);
    vpi_printf("T|other remove=%d\n", (int)vpi_remove_cb(removed));
    vpiHandle discard = after(2, on_removed);
    vpi_printf("T|other discard=%d\n", (int)vpi_remove_cb(discard));
    late = after(5, on_late);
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
    s_vpi_vlog_info info = {0};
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

    vpi_get_vlog_info(&info);
    pthread_create(&th[0], NULL, other, &info);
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
  timeunit 1ns;
  timeprecision 1ps;
  logic [7:0] a = 8'h5a;
  logic [7:0] b = 8'h00;
  logic [7:0] words [0:1];
  initial words[1] = 8'd11;
  initial #40 $display("T|design b=%0d word=%0d", b, words[1]);
endmodule
"#;

fn run(tag: &str, c: &str, sv: &str) -> Vec<String> {
    let dir = std::env::temp_dir().join(format!("xezim_vpithr_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("t.c"), c).unwrap();
    std::fs::write(dir.join("top.sv"), sv).unwrap();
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
    text.lines()
        .filter(|l| l.starts_with("T|"))
        .map(str::to_owned)
        .collect()
}

/// Time, reads, writes and callbacks work from another thread. Future and
/// same-slot callback reasons keep their scheduler ordering (§38.36.2).
#[test]
fn vpi_calls_from_another_thread_reach_the_waiting_simulator() {
    let got = run("callback", C, SV);
    let want = vec![
        "T|other t=25 a=90",
        "T|other binary=01011010",
        "T|other b=7",
        "T|other metadata argv=1 net=1",
        "T|other array 11 -> 33",
        "T|other scale module=-9/-12 design=-12/-12",
        "T|other replaced pending=0 time=25",
        "T|other pending=1 due=27",
        "T|other callback=1",
        "T|other remove=1",
        "T|other discard=1",
        "T|simulator b=7 changed=0",
        "T|together bad=0",
        "T|timer same-slot-rw t=25",
        "T|timer next t=27",
        "T|timer read-only t=28 scaled=0.028",
        "T|read-only worker error callback=1",
        "T|read-only zero delay refused=1",
        "T|read-only delayed put refused=1",
        "T|timer read-only-same-slot t=28",
        "T|timer start t=29 scaled=0.029",
        "T|timer start-same-slot t=29",
        "T|timer end t=29 scaled=0.029",
        "T|other matured pending=0 time=30",
        "T|other running callback=1",
        "T|started slot refused=1",
        "T|late t=30 b=7 changed=1 removed_ran=0",
        "T|timer end-same-slot t=30",
        "T|design b=7 word=33",
        "T|timer finish t=40000",
    ];
    assert_eq!(got, want);
}

/// A worker can inspect a system call's argument frame during compiletf and
/// calltf, and can supply the system function's return value (§38.33).
#[test]
fn vpi_system_function_frame_is_available_to_worker() {
    let c = r#"
#include <pthread.h>
#include <string.h>
#include "vpi_user.h"

static void *inspect(void *put_result) {
    vpiHandle call = vpi_handle(vpiSysTfCall, NULL);
    if (!call) {
        vpi_printf("T|missing frame\n");
        return NULL;
    }
    vpiHandle iter = vpi_iterate(vpiArgument, call);
    vpiHandle first = vpi_scan(iter);
    vpiHandle second = vpi_scan(iter);
    s_vpi_value val = {.format = vpiIntVal};
    vpi_get_value(first, &val);
    int a = val.value.integer;
    val.format = vpiIntVal;
    vpi_get_value(second, &val);
    int b = val.value.integer;
    vpi_printf("T|%s name=%s size=%d type=%d args=%d,%d\n",
               put_result ? "call" : "compile", vpi_get_str(vpiName, call),
               vpi_get(vpiSize, call), vpi_get(vpiFuncType, call), a, b);
    vpiHandle registration = vpi_handle(vpiUserSystf, call);
    vpiHandle registrations = vpi_iterate(vpiUserSystf, NULL);
    vpiHandle first_registration = vpi_scan(registrations);
    s_vpi_systf_data info = {0};
    vpi_get_systf_info(registration, &info);
    int registered = info.tfname && strcmp(info.tfname, "$worker_sum") == 0
        && info.type == vpiSysFunc && info.sysfunctype == vpiIntFunc
        && vpi_compare_objects(registration, first_registration);
    static int marker;
    int userdata = put_result ? vpi_get_userdata(call) == &marker
                              : vpi_put_userdata(call, &marker);
    vpi_printf("T|registration=%d userdata=%d\n", registered, userdata);
    if (put_result) {
        val.format = vpiIntVal;
        val.value.integer = a + b;
        vpi_put_value(call, &val, NULL, vpiNoDelay);
    }
    vpi_free_object(first);
    vpi_free_object(second);
    vpi_free_object(iter);
    vpi_free_object(first_registration);
    vpi_free_object(registrations);
    vpi_free_object(registration);
    vpi_free_object(call);
    return NULL;
}

static PLI_INT32 compile(PLI_BYTE8 *unused) {
    pthread_t worker;
    (void)unused;
    if (pthread_create(&worker, NULL, inspect, NULL) == 0)
        pthread_join(worker, NULL);
    return 0;
}

static PLI_INT32 invoke(PLI_BYTE8 *user) {
    pthread_t worker;
    if (pthread_create(&worker, NULL, inspect, user) == 0)
        pthread_join(worker, NULL);
    return 0;
}

static void boot(void) {
    static PLI_BYTE8 return_result;
    s_vpi_systf_data data;
    memset(&data, 0, sizeof data);
    data.type = vpiSysFunc;
    data.sysfunctype = vpiIntFunc;
    data.tfname = "$worker_sum";
    data.compiletf = compile;
    data.calltf = invoke;
    data.user_data = &return_result;
    vpi_register_systf(&data);
}
void (*vlog_startup_routines[])(void) = {boot, 0};
"#;
    let sv = r#"
module top;
  initial begin
    for (int i = 0; i < 2; i++)
      $display("T|result=%0d", $worker_sum(30 + i, 12));
    $finish;
  end
endmodule
"#;
    assert_eq!(
        run("systf", c, sv),
        [
            "T|compile name=$worker_sum size=32 type=1 args=30,12",
            "T|registration=1 userdata=1",
            "T|call name=$worker_sum size=32 type=1 args=30,12",
            "T|registration=1 userdata=1",
            "T|call name=$worker_sum size=32 type=1 args=31,12",
            "T|registration=1 userdata=1",
            "T|result=42",
            "T|result=43",
        ],
    );
}

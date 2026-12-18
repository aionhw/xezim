#include <math.h>
#include <stdint.h>
#include "vpi_user.h"

/* IEEE 1800-2023 §38.13, §38.34, §38.36.1. */
static void check(int ok, const char *what) {
    if (!ok) vpi_printf("VPI FAIL: %s\n", what);
}

static vpiHandle signal(const char *name) {
    vpiHandle h = vpi_handle_by_name((PLI_BYTE8 *)name, NULL);
    check(h != NULL, name);
    return h;
}

static uint64_t get_time(vpiHandle h) {
    s_vpi_time t = {.type = vpiSimTime};
    vpi_get_time(h, &t);
    return ((uint64_t)t.high << 32) | t.low;
}

static vpiHandle put(const char *name, s_vpi_value v, s_vpi_time *t, int flags) {
    vpiHandle h = signal(name);
    vpiHandle event = vpi_put_value(h, &v, t, flags);
    vpi_release_handle(h);
    return event;
}

static vpiHandle put_int(const char *name, int n, uint64_t delay, int flags) {
    s_vpi_value v = {.format = vpiIntVal, .value.integer = n};
    s_vpi_time t = {.type = vpiSimTime, .high = delay >> 32, .low = (uint32_t)delay};
    return put(name, v, &t, flags);
}

static void pending(vpiHandle h, uint64_t due) {
    check(vpi_get(vpiType, h) == vpiSchedEvent, "scheduled handle type");
    check(vpi_get(vpiScheduled, h) == 1, "event pending");
    /* xezim extension, analogous to the time-queue query in §38.13. */
    check(get_time(h) == due, "scheduled event due tick");
    s_vpi_time t = {.type = vpiScaledRealTime};
    vpi_get_time(h, &t);
    check(t.real == (double)due, "scheduled event due time in simulation units");
}

static void cancel(vpiHandle h) {
    if (h) vpi_put_value(h, NULL, NULL, vpiCancelEvent);
    check(vpi_chk_error(NULL) == 0, "cancel event reported an error");
}

enum { PURE = vpiPureTransportDelay | vpiReturnEvent };
static vpiHandle victim, live_inertial, live_transport;

struct trace {
    unsigned count, length;
    int values[4];
    uint64_t times[4];
};

static struct trace inertial = {0, 1, {14}, {5000}};
/* Equal-tick callbacks below also exercise xezim's submission-order policy. */
static struct trace transport = {0, 3, {21, 22, 24}, {2000, 3000, 3000}};
static struct trace pure = {0, 4, {31, 32, 34, 33}, {2000, 3000, 3000, 4000}};

static PLI_INT32 changed(p_cb_data cb) {
    struct trace *trace = (struct trace *)cb->user_data;
    unsigned i = trace->count++;
    check(i < trace->length && cb->value->value.integer == trace->values[i] &&
          get_time(NULL) == trace->times[i], "value change order, payload or maturity time");
    if (trace == &transport && cb->value->value.integer == 24) {
        pending(victim, 3000);
        cancel(victim);
        victim = NULL;
        vpiHandle event = put_int("top.reaction", 42, 0, PURE);
        pending(event, 3000);
        vpi_release_handle(event);
    }
    return 0;
}

static void watch(const char *name, struct trace *trace) {
    s_vpi_time t = {.type = vpiSimTime};
    s_vpi_value v = {.format = vpiIntVal};
    vpiHandle h = signal(name);
    s_cb_data cb = {.reason = cbValueChange, .cb_rtn = changed, .obj = h,
                    .time = &t, .value = &v, .user_data = (PLI_BYTE8 *)trace};
    vpiHandle cb_handle = vpi_register_cb(&cb);
    check(cb_handle != NULL, "register cbValueChange");
    vpi_release_handle(cb_handle);
    vpi_release_handle(h);
}

static void rejected(s_vpi_value *v, s_vpi_time *t) {
    vpiHandle h = signal("top.inertial");
    check(vpi_put_value(h, v, t, vpiInertialDelay | vpiReturnEvent) == NULL,
          "invalid put returned an event");
    check(vpi_chk_error(NULL) == vpiError, "invalid put did not report vpiError");
    vpi_release_handle(h);
}

static PLI_INT32 readonly(p_cb_data cb) {
    (void)cb;
    s_vpi_time t = {.type = vpiSimTime, .low = 100};
    s_vpi_value v = {.format = vpiIntVal, .value.integer = 99};
    rejected(&v, &t);
    pending(live_inertial, 5000);
    return 0;
}

void schedule_puts(void) {
    check(put_int("top.reaction", 1, 5000, vpiNoDelay | vpiReturnEvent) == NULL,
          "no-delay put returned a scheduled event handle");
    vpiHandle reaction = signal("top.reaction");
    s_vpi_value readback = {.format = vpiIntVal};
    vpi_get_value(reaction, &readback);
    check(readback.value.integer == 1, "no-delay put was not immediate");
    vpi_free_object(reaction);

    watch("top.inertial", &inertial);
    watch("top.transport", &transport);
    watch("top.pure_value", &pure);

    vpiHandle early = put_int("top.inertial", 11, 1000, PURE);
    vpiHandle same = put_int("top.inertial", 12, 4000, PURE);
    vpiHandle late = put_int("top.inertial", 13, 6000, PURE);
    vpiHandle other = put_int("top.other", 15, 1500, PURE);
    live_inertial = put_int("top.inertial", 14, 4000, vpiInertialDelay | vpiReturnEvent);
    check(vpi_get(vpiScheduled, early) == 0 && vpi_get(vpiScheduled, same) == 0 &&
          vpi_get(vpiScheduled, late) == 0, "inertial removed all same-target events");
    cancel(early);
    cancel(same);
    cancel(late);
    pending(other, 2500);
    check(vpi_release_handle(other) == 1, "release scheduled event handle");

    early = put_int("top.transport", 21, 1000, PURE);
    same = put_int("top.transport", 22, 2000, PURE);
    late = put_int("top.transport", 23, 5000, PURE);
    live_transport = put_int("top.transport", 24, 2000, vpiTransportDelay | vpiReturnEvent);
    pending(early, 2000);
    pending(same, 3000);
    check(vpi_get(vpiScheduled, late) == 0, "transport removed strictly later event");
    vpi_free_object(early);
    vpi_free_object(same);
    cancel(late);
    victim = put_int("top.victim", 99, 2000, PURE);

    check(put_int("top.pure_value", 33, 3000, vpiPureTransportDelay) == NULL,
          "put without return flag returned a handle");
    put_int("top.pure_value", 31, 1000, vpiPureTransportDelay);
    put_int("top.pure_value", 32, 2000, vpiPureTransportDelay);
    put_int("top.pure_value", 34, 2000, vpiPureTransportDelay);

    early = put_int("top.side", 51, 1000, PURE);
    same = put_int("top.side", 52, 1000, vpiInertialDelay | vpiReturnEvent);
    cancel(same);
    check(vpi_get(vpiScheduled, early) == 0, "cancel preserved earlier cancellation");
    vpi_free_object(early);

    vpiHandle zero = put_int("top.zero", 9, 0, PURE);
    pending(zero, 1000);
    vpi_release_handle(zero);
    vpiHandle cancelled = put_int("top.cancelled", 9, 0, PURE);
    pending(cancelled, 1000);
    cancel(cancelled);

    s_vpi_time t = {.type = vpiScaledRealTime, .real = 0.5006};
    s_vpi_value v = {.format = vpiIntVal, .value.integer = 61};
    vpiHandle scaled = put("top.scaled", v, &t, PURE);
    pending(scaled, 1501);
    vpi_release_handle(scaled);
    t.real = 0.003;
    scaled = put("top.child.scaled", v, &t, PURE);
    pending(scaled, 4000);
    vpi_release_handle(scaled);
    vpiHandle big = put_int("top.idle", 99, UINT64_C(0x100000005), PURE);
    pending(big, UINT64_C(0x1000003ed));
    vpi_release_handle(big);

    put_int("top.payload.hi", 11, 1000, vpiPureTransportDelay);
    put_int("top.payload.lo", 7, 1000, vpiPureTransportDelay);
    t = (s_vpi_time){.type = vpiSimTime, .low = 2000};
    /* 4'bx01z. Reuse the caller's buffer after it has been queued. */
    s_vpi_vecval bits = {.aval = 0xa, .bval = 0x9};
    v = (s_vpi_value){.format = vpiVectorVal, .value.vector = &bits};
    put("top.payload.lo", v, &t, vpiInertialDelay);
    bits.aval = bits.bval = 0;
    put_int("top.mem[8]", 0x23, 3000, vpiPureTransportDelay);
    put_int("top.mem[7]", 0xA5, 2000, vpiInertialDelay);
    put_int("top.net_value[0]", 1, 2000, vpiPureTransportDelay);
    v = (s_vpi_value){.format = vpiRealVal, .value.real = 16777216.25};
    put("top.sr", v, &t, vpiPureTransportDelay);
    put("top.r", v, &t, vpiPureTransportDelay);
    check(put_int("top.held", 88, 0, vpiForceFlag | vpiReturnEvent) == NULL,
          "force returned a scheduled event handle");
    put_int("top.held", 91, 2000, vpiPureTransportDelay);
    put_int("top.held", 92, 4000, vpiPureTransportDelay);

    v = (s_vpi_value){.format = vpiIntVal, .value.integer = 99};
    rejected(&v, NULL);
    rejected(NULL, &t);
    t.type = vpiSuppressTime;
    rejected(&v, &t);
    t.type = vpiScaledRealTime;
    t.real = -1;
    rejected(&v, &t);
    t.real = NAN;
    rejected(&v, &t);
    t.real = INFINITY;
    rejected(&v, &t);
    t.type = vpiSimTime;
    t.low = 2000;
    v.format = vpiObjTypeVal;
    rejected(&v, &t);
    pending(live_inertial, 5000);

    t.low = 0;
    s_cb_data cb = {.reason = cbReadOnlySynch, .cb_rtn = readonly, .time = &t};
    vpiHandle ro = vpi_register_cb(&cb);
    check(ro != NULL, "register cbReadOnlySynch");
    vpi_release_handle(ro);
}

void release_held(void) {
    vpiHandle h = signal("top.held");
    s_vpi_value v = {.format = vpiIntVal};
    vpi_put_value(h, &v, NULL, vpiReleaseFlag | vpiReturnEvent);
    vpi_free_object(h);
}

void put_zero(const char *name, int value) {
    put_int(name, value, 0, vpiInertialDelay);
}

void put_post_nba(int value) {
    put_zero("post_nba.inertial", value);
    put_int("post_nba.transport", value, 0, vpiTransportDelay);
    put_int("post_nba.pure_value", value, 0, vpiPureTransportDelay);
    put_int("post_nba.immediate", value, 0, vpiNoDelay);
}

static PLI_INT32 post_nba_readonly(p_cb_data cb) {
    vpiHandle h = signal((const char *)cb->user_data);
    s_vpi_value v = {.format = vpiIntVal};
    vpi_get_value(h, &v);
    vpi_printf("T|readonly %u %d\n", (unsigned)get_time(NULL), v.value.integer);
    vpi_release_handle(h);
    return 0;
}

static void post_nba_callback(int reason, PLI_INT32 (*fn)(p_cb_data), PLI_BYTE8 *name) {
    s_vpi_time t = {.type = vpiSimTime};
    s_cb_data cb = {.reason = reason, .cb_rtn = fn, .time = &t, .user_data = name};
    vpiHandle h = vpi_register_cb(&cb);
    check(h != NULL, "register post-NBA synchronization callback");
    vpi_release_handle(h);
}

static PLI_INT32 post_nba_write(p_cb_data cb) {
    static int count;
    put_zero((const char *)cb->user_data, ++count);
    post_nba_callback(cbReadOnlySynch, post_nba_readonly, cb->user_data);
    return 0;
}

static PLI_INT32 nested_post_nba_change(p_cb_data cb) {
    post_nba_callback(cbReadWriteSynch, post_nba_write, cb->user_data);
    return 0;
}

void watch_post_nba(int nested) {
    vpiHandle src = signal(nested ? "nested.q" : "post_nba.q");
    const char *target = nested ? "nested.from_callback" : "post_nba.from_callback";
    s_vpi_time t = {.type = vpiSimTime};
    s_vpi_value v = {.format = vpiIntVal};
    s_cb_data cb = {.reason = cbValueChange, .obj = src, .time = &t, .value = &v,
                    .cb_rtn = nested ? nested_post_nba_change : post_nba_write,
                    .user_data = (PLI_BYTE8 *)target};
    vpiHandle h = vpi_register_cb(&cb);
    check(h != NULL, "register post-NBA cbValueChange");
    vpi_release_handle(h);
    vpi_release_handle(src);
}

void check_puts(void) {
    check(inertial.count == inertial.length && transport.count == transport.length &&
          pure.count == pure.length && victim == NULL, "all maturity callbacks fired");
    check(vpi_get(vpiScheduled, live_inertial) == 0, "inertial event fired");
    check(vpi_get(vpiScheduled, live_transport) == 0, "transport event fired");
    cancel(live_inertial);
    cancel(live_transport);
}

void schedule_replay(void) {
    put_int("replay.payload.lo", 2, 4000, vpiPureTransportDelay);
    put_int("replay.payload.lo", 3, 4000, vpiPureTransportDelay);
    put_int("replay.payload.hi", 9, 5000, vpiPureTransportDelay);
}

void replace_replay(void) {
    vpiHandle h = put_int("replay.payload.hi", 8, 1000, vpiInertialDelay | vpiReturnEvent);
    pending(h, 4000);
    cancel(h);
}

#ifdef TEST_NESTED_PUTS
extern int await_put(void);
static vpiHandle preactive_victim;

static PLI_INT32 cancel_before_active(p_cb_data cb) {
    (void)cb;
    pending(preactive_victim, 5000);
    cancel(preactive_victim);
    vpi_printf("T|pre-active %u\n", (unsigned)get_time(NULL));
    return 0;
}

int enter_wait(void) {
    put_int("nested.visible", 7, 4000, vpiPureTransportDelay);
    preactive_victim = put_int("nested.victim", 9, 4000, PURE);
    s_vpi_time dt = {.type = vpiSimTime, .low = 4000};
    s_cb_data cb = {.reason = cbAfterDelay, .cb_rtn = cancel_before_active, .time = &dt};
    vpiHandle timer = vpi_register_cb(&cb);
    check(timer != NULL, "register cbAfterDelay");
    vpi_free_object(timer);
    return await_put();
}
#endif

static vpiHandle first_clock_watch, second_clock_watch;

static PLI_INT32 second_batched_clock(p_cb_data cb) {
    vpi_printf("T|second clock %llu %d\n", (unsigned long long)get_time(NULL),
               cb->value->value.integer);
    vpi_remove_cb(second_clock_watch);
    return 0;
}

static vpiHandle watch_batched_clock(const char *name, PLI_INT32 (*fn)(p_cb_data)) {
    vpiHandle clk = signal(name);
    s_vpi_value val = {.format = vpiIntVal};
    s_cb_data cb = {.reason = cbValueChange, .cb_rtn = fn, .obj = clk, .value = &val};
    vpiHandle h = vpi_register_cb(&cb);
    check(h != NULL, "register clock value change");
    vpi_release_handle(clk);
    return h;
}

static PLI_INT32 first_batched_clock(p_cb_data cb) {
    (void)cb;
    vpiHandle other = signal("batched_clocks.clk_b");
    s_vpi_value current = {.format = vpiIntVal};
    vpi_get_value(other, &current);
    vpi_printf("T|first clock %llu %d\n", (unsigned long long)get_time(NULL),
               current.value.integer);
    vpi_release_handle(other);
    second_clock_watch = watch_batched_clock("batched_clocks.clk_b", second_batched_clock);
    vpi_remove_cb(first_clock_watch);
    return 0;
}

static PLI_INT32 put_first_clock_edges(p_cb_data cb) {
    (void)cb;
    put_int("batched_clocks.clk_a", 1, 0, vpiInertialDelay);
    put_int("batched_clocks.clk_b", 1, 0, vpiInertialDelay);
    return 0;
}

void schedule_batched_clocks(void) {
    first_clock_watch = watch_batched_clock("batched_clocks.clk_a", first_batched_clock);
    post_nba_callback(cbReadWriteSynch, put_first_clock_edges, NULL);
}

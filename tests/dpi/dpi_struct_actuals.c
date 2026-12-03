/* IEEE 1800-2023 35.5.6, 35.6.1, H.7.8: unpacked struct formals (#1688). */
typedef struct { double r; float sr; int k; } rec_c_t;
typedef struct { rec_c_t recs[2]; int tag; } holder_c_t;

extern void sv_clear_j(void);

double dsa_read(const rec_c_t *p) { return p->r + (double)p->sr + (double)p->k; }
void dsa_inout(rec_c_t *p) { p->r += 1.5; p->sr += 0.5f; p->k += 10; }
void dsa_out(rec_c_t *p) { p->r = 7.25; p->sr = 0.75f; p->k = 42; }
double dsa_sum2(const rec_c_t *a) { return dsa_read(&a[0]) * 100 + dsa_read(&a[1]); }
void dsa_inc2(rec_c_t *a) { a[0].k += 1; a[1].k += 2; }
int dsa_holder(const holder_c_t *h) { return h->recs[0].k * 100 + h->recs[1].k * 10 + h->tag; }
void dsa_holder_io(holder_c_t *h) { h->recs[1].k += 5; h->tag += 1; }
void dsa_inout_ctx(rec_c_t *p) { p->k += 100; sv_clear_j(); }

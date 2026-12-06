/* IEEE 1800-2023 §35.5.6, H.7.6 and H.7.8. */
typedef struct {
    double v;
    int k;
} sample_t;

double dpi_td_sum(const double v[3])
{
    return v[0] + v[1] + v[2];
}

void dpi_td_fill(double v[3])
{
    v[0] = 10.0;
    v[1] = 11.5;
    v[2] = 13.0;
}

void dpi_td_increment(int v[4])
{
    for (int i = 0; i < 4; ++i)
        v[i] += i + 1;
}

double dpi_td_structs(const sample_t a[2])
{
    return a[0].v + a[1].v + a[0].k + a[1].k;
}

int dpi_td_matrix(const double a[2][3], const double b[2][3])
{
    return (int)(a[0][1] + 2 * a[1][0] + 4 * a[1][2] +
                 b[0][1] + 2 * b[1][0] + 9 * b[1][2]);
}

int dpi_td_sum_ints(const int v[4])
{
    return v[0] + 10 * v[1] + 100 * v[2] + 1000 * v[3];
}

extern double dpi_td_export_sum(const double v[3]);

double dpi_td_call_export(void)
{
    const double v[3] = {1.0, 10.0, 100.0};
    return dpi_td_export_sum(v);
}

int dpi_td_scalar(int x)
{
    return x;
}

double dpi_td_scale(double x)
{
    return 10.0 * x;
}

typedef struct { int a[3]; int b; } group_t;

int dpi_td_group(const group_t *g)
{
    return g->a[0] + 10*g->a[1] + 100*g->a[2] + 1000*g->b;
}

int dpi_td_counted(const int v[3])
{
    return v[0] + 10 * v[1] + 100 * v[2];
}

typedef struct { int a[2]; int b; } unit_group_t;

int dpi_td_unit_group(const unit_group_t *g)
{
    return g->a[0] + 10 * g->a[1] + 100 * g->b;
}

extern int dpi_td_export_group(const unit_group_t *);

int dpi_td_call_group(void)
{
    const unit_group_t g = {{1, 2}, 3};
    return dpi_td_export_group(&g);
}

typedef struct { int a[8]; int b; } bus_group_t;

void dpi_td_fill_bus_group(bus_group_t *g)
{
    for (int i = 0; i < 8; i++) g->a[i] = i + 1;
    g->b = 777;
}

int dpi_td_bus_group(const bus_group_t *g)
{
    return g->a[0] + 10 * g->a[7] + g->b;
}

extern int dpi_td_export_bus(const int v[8]);
extern int dpi_td_unit_shadow(int v);
extern int dpi_td_top_shadow(const double v[3]);
extern void dpi_td_child_shadow(unit_group_t v[2]);
extern int dpi_td_unit_static_c(const int v[2]);
extern int dpi_td_hot_unit_c(int x);

int dpi_td_call_bus(void)
{
    const int v[8] = {1, 2, 3, 4, 5, 6, 7, 8};
    return dpi_td_export_bus(v);
}

int dpi_td_call_unit_shadow(void)
{
    return dpi_td_unit_shadow(42);
}

int dpi_td_call_top_shadow(void)
{
    const double v[3] = {1.0, 2.0, 3.0};
    return dpi_td_top_shadow(v);
}

int dpi_td_child_rows(const unit_group_t v[2])
{
    return v[0].a[0] + 10 * v[0].a[1] + 100 * v[0].b +
           1000 * v[1].a[0] + 10000 * v[1].a[1] + 100000 * v[1].b;
}

int dpi_td_call_child_shadow(void)
{
    unit_group_t v[2] = {{{0, 0}, 0}, {{0, 0}, 0}};
    dpi_td_child_shadow(v);
    return dpi_td_child_rows(v);
}

int dpi_td_call_unit_static(int a, int b)
{
    const int v[2] = {a, b};
    return dpi_td_unit_static_c(v);
}

int dpi_td_warm_unit_hot(int n, int x)
{
    int last = 0;
    for (int i = 0; i < n; ++i)
        last = dpi_td_hot_unit_c(x);
    return last;
}

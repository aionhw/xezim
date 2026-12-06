/* IEEE 1800-2023 §3.12.1, §6.20.2, §13.4.2, §35.5.4 */
extern int dpi_iso_rec_c(int n);
extern int dpi_iso_fa_c(int x);
extern int dpi_iso_trec_c(int n, int *out);
extern int dpi_iso_stat_out_c(int x, int *out);
extern int dpi_iso_blk_c(int x);
extern int dpi_iso_tsusp_c(int x, int *out);

int dpi_iso_call_rec(int reps, int n)
{
    int last = 0;
    for (int i = 0; i < reps; ++i)
        last = dpi_iso_rec_c(n);
    return last;
}

int dpi_iso_call_fa(int reps, int x)
{
    int last = 0;
    for (int i = 0; i < reps; ++i)
        last = dpi_iso_fa_c(x);
    return last;
}

int dpi_iso_call_trec(int n, int *r)
{
    int out = -1;
    (void)dpi_iso_trec_c(n, &out);
    *r = out;
    return 0;
}

int dpi_iso_call_stat_out(int x)
{
    int out = -1;
    int r = dpi_iso_stat_out_c(x, &out);
    return (out == r) ? r : -999;
}

int dpi_iso_call_blk(int x)
{
    return dpi_iso_blk_c(x);
}

int dpi_iso_call_tsusp(int x, int *r)
{
    int out = -1;
    (void)dpi_iso_tsusp_c(x, &out);
    *r = out;
    return 0;
}

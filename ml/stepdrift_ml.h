/* stepdrift_ml.h - learning code behind stepdrift: anchor choice, template and
 * driver learning, drift statistics, reconciliation, long-step listing.
 *
 * Yunus Emre Vurgun & Fable 5.2 - MIT licence.
 *
 * Boundary rules (extern "C"):
 *   - Plain pointers plus lengths, POD structs, caller-allocated outputs.
 *     Nothing allocated here is handed out and nothing is freed by the caller.
 *   - No exception crosses the boundary: every function returns a status.
 *   - Status 0 (SDML_OK) means every output is valid; otherwise outputs may be
 *     partly written and must be ignored.
 *   - Deterministic: same input, same output, bit for bit. No randomness.
 *   - Time is any finite double in one unit (seconds in the stepdrift tool).
 *
 * Data model. The caller turns the log into a list of transitions sorted by
 * time: type[i] is a small integer id (0..n_types-1) naming "Signal+" or
 * "Signal-", t[i] its timestamp. A cycle is the run of transitions from one
 * anchor occurrence up to (not including) the next; `bounds` holds the index
 * of each cycle's first transition plus a final entry equal to n.
 */
#ifndef STEPDRIFT_ML_H
#define STEPDRIFT_ML_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define SDML_OK 0
#define SDML_ERR_ARG 1     /* NULL, bad length, unsorted or non-finite time    */
#define SDML_ERR_NODATA 2  /* too little data for this step                    */
#define SDML_ERR_CAP 3     /* a caller buffer is too small                     */
#define SDML_ERR_STATS 4   /* a numerics kernel refused the data               */
#define SDML_ERR_ALLOC 5   /* out of memory                                    */

#define SDML_MAX_TEMPLATE 64

/* Cycle classes written by sdml_learn_template. */
#define SDML_CYCLE_REGULAR 0
#define SDML_CYCLE_IRREGULAR 1
#define SDML_CYCLE_INCOMPLETE 2 /* last cycle only: a strict start of the template */

typedef struct {
    double count_tolerance;  /* anchor candidates: count within this fraction of
                                the median count (default 0.2)                 */
    double alpha;            /* significance level for a drift (default 0.01)   */
    double min_effect_mads;  /* a drift must exceed this many early MADs (3)    */
    double late_mads;        /* "long step": median + this many MADs (6)        */
    double mad_floor;        /* smallest MAD ever used, in time units: the log's
                                timestamp resolution (default 0)                */
    int32_t min_cycles;      /* fewer regular cycles than this: no drift test
                                (default 30)                                    */
} sdml_params;

void sdml_default_params(sdml_params *p);

/* ---- 1. anchor ---------------------------------------------------------- */

typedef struct {
    int64_t count;         /* occurrences in the log                            */
    double period_median;  /* median time between occurrences (0 if < 2)       */
    double period_cv;      /* std / mean of those periods (0 if < 3 occurrences)*/
    int32_t candidate;     /* 1 if count is within tolerance of the median count
                              and there are at least 3 occurrences             */
} sdml_type_stat;

/* Fills stats[0..n_types) and sets *chosen to the candidate with the smallest
 * period_cv (ties: the one that occurs first in the log). SDML_ERR_NODATA when
 * no type qualifies. */
int32_t sdml_choose_anchor(const int32_t *type, const double *t, size_t n,
                           int32_t n_types, const sdml_params *p,
                           sdml_type_stat *stats, int32_t *chosen);

/* Cut the log at every occurrence of `anchor`. bounds needs room for
 * n_cycles + 1 entries (anchor count + 1 is always enough). Transitions before
 * the first anchor belong to no cycle. SDML_ERR_NODATA if the anchor never
 * occurs. */
int32_t sdml_cut_cycles(const int32_t *type, size_t n, int32_t anchor,
                        size_t *bounds, size_t bounds_cap, size_t *n_cycles);

/* ---- 2. template -------------------------------------------------------- */

/* The most frequent ordering of types among the cycles (the last cycle does
 * not vote when there are three or more, because the log may end inside it)
 * is the template. status[k] is a SDML_CYCLE_* class for every cycle k.
 * *support is how many cycles have exactly the template ordering. */
int32_t sdml_learn_template(const int32_t *type, size_t n, const size_t *bounds,
                            size_t n_cycles, int32_t *tmpl, size_t tmpl_cap,
                            size_t *tmpl_len, size_t *support, uint8_t *status);

/* ---- 3. timing diagram -------------------------------------------------- */

typedef struct {
    int32_t driver;        /* template index of the step it waits on, -1 for 0 */
    double median_delay;   /* median of (t_step - t_driver) over regular cycles */
    double mad;            /* raw median absolute deviation of that delay      */
    double mad_used;       /* max(mad, params.mad_floor)                       */
    double mad_diff;       /* MAD of cycle-to-cycle differences of the delay:
                              the jitter left once drift is removed; this is
                              what ranks the candidate drivers               */
} sdml_step;

/* For every template step after the anchor, the driver is the earlier step
 * whose delay has the smallest mad_diff over the regular cycles (ties: nearest
 * in time). Writes steps[0..tmpl_len), and for every regular cycle (a row) the
 * delay of every step to its driver in delays[row * tmpl_len + step] (column 0
 * is 0), the sequence duration (first to last step) in durations[row], and the
 * cycle number in row_cycle[row]. *n_rows is the number of regular cycles; if
 * it exceeds row_cap the call returns SDML_ERR_CAP with *n_rows set. */
int32_t sdml_learn_steps(const double *t, const size_t *bounds, size_t n_cycles,
                         const uint8_t *status, size_t tmpl_len,
                         const sdml_params *p, sdml_step *steps, double *delays,
                         double *durations, size_t *row_cycle, size_t row_cap,
                         size_t *n_rows);

/* ---- 4. drift ----------------------------------------------------------- */

typedef struct {
    double slope;          /* Theil-Sen slope, per row                          */
    double intercept;
    double mk_z;           /* Mann-Kendall score                                */
    double mk_p;           /* two-sided p-value                                 */
    double mk_tau;         /* Kendall's tau                                     */
    size_t change_row;     /* CUSUM change point: first row of the new level    */
    double level_before;   /* median of rows before the change point            */
    double level_after;    /* median of rows from the change point on           */
    double early_median;   /* median of the first third                         */
    double late_median;    /* median of the last third                          */
    double early_mad;      /* max(MAD of the first third, mad_floor)            */
    double delta;          /* late_median - early_median                        */
    double effect_mads;    /* |delta| / early_mad                               */
    int32_t direction;     /* +1 slower, -1 faster, 0 no significant change     */
    int32_t abrupt;        /* 1 when a two-level step fits better than a line   */
    int32_t sampled;       /* 1 if Theil-Sen / Mann-Kendall used a subsample     */
} sdml_drift_result;

/* y[i * stride] for i in 0..n. Needs n >= max(params.min_cycles, 9). The
 * Theil-Sen and Mann-Kendall pair counts grow with n squared, so above 2000
 * rows they use 2000 evenly spaced rows (sampled = 1); everything else uses
 * all rows. */
int32_t sdml_drift(const double *y, size_t n, size_t stride,
                   const sdml_params *p, sdml_drift_result *out);

/* ---- 5. reconcile ------------------------------------------------------- */

typedef struct {
    double early_median;        /* sequence duration, median of first third    */
    double late_median;         /* sequence duration, median of last third     */
    double total_change;        /* late_median - early_median                  */
    double chain_change;        /* sum of the step changes on the chain        */
    double explained;           /* part of the chain change from slowed steps  */
    double other_chain_change;  /* chain change from steps not flagged slowed  */
    double median_gap;          /* total_change - chain_change: medians do not
                                   add exactly                                 */
    double remainder;           /* total_change - explained
                                   == other_chain_change + median_gap          */
} sdml_reconcile_result;

/* The chain is the path from the last template step back to the anchor through
 * the drivers; the sequence duration is the sum of the delays on it in every
 * cycle. on_chain[i] and step_change[i] (median of the last third of step i's
 * delays minus median of the first third) are written for every step.
 * slowed[i] != 0 marks the steps reported as slower. */
int32_t sdml_reconcile(const double *delays, const double *durations,
                       size_t n_rows, size_t tmpl_len, const sdml_step *steps,
                       const uint8_t *slowed, uint8_t *on_chain,
                       double *step_change, sdml_reconcile_result *out);

/* ---- 6. long steps ------------------------------------------------------ */

typedef struct {
    size_t row;
    size_t step;
    double delay;
    double limit;   /* median + late_mads * mad_used                           */
    double score;   /* (delay - median) / mad_used                             */
} sdml_long;

/* Every (row, step) whose delay exceeds the limit. per_step_counts[tmpl_len]
 * gets the full count per step, *n_total the overall count; out receives the
 * `cap` highest scores (ties: lower row, then lower step), in that order. */
int32_t sdml_long_steps(const double *delays, size_t n_rows, size_t tmpl_len,
                        const sdml_step *steps, const sdml_params *p,
                        sdml_long *out, size_t cap, size_t *n_written,
                        size_t *n_total, size_t *per_step_counts);

#ifdef __cplusplus
}
#endif

#endif /* STEPDRIFT_ML_H */

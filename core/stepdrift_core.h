/* stepdrift_core.h - sequence watcher for machine cycles.
 *
 * Yunus Emre Vurgun & Fable 5.2 - MIT licence.
 *
 * What it does: given a learned template of one machine cycle (the transitions
 * in their normal order, which earlier transition each one waits on, how long
 * it normally takes and how much spread is normal), the watcher takes
 * transitions one at a time, each with its timestamp, and reports
 *   - LATE         a step took longer than its limit,
 *   - MISSING      a step never arrived before the next cycle began,
 *   - OUT_OF_ORDER a step arrived while an earlier one in the template was
 *                  still outstanding (reported once per outstanding step; if it
 *                  never comes, MISSING follows at the next cycle start),
 *   - EXTRA        a transition that does not belong at this point,
 *   - STALLED      (poll) the cycle is waiting longer than the limit allows,
 *   - CYCLE_DONE   every step of the template arrived.
 *
 * Contract:
 *   - No allocation, no globals, no I/O, no libc calls beyond <stddef.h> and
 *     <stdint.h>. The whole state is the sd_watcher struct (about 1 KB), owned
 *     by the caller. The template is read through a caller-owned pointer that
 *     must stay valid and unchanged while the watcher is in use.
 *   - Output goes to a caller-owned sd_event array. Events beyond its capacity
 *     are counted in sd_watcher.dropped and not stored.
 *   - A "transition" is a small integer id chosen by the caller (for example
 *     0 = "Clamp_Closed+", 1 = "Clamp_Closed-"). Time is any finite double in
 *     one unit (seconds in the stepdrift tool); the delays and tolerances in
 *     the template use the same unit.
 *   - Timestamps must not go backwards. Return values: >= 0 is the number of
 *     events written (or that would have been written), negative is an error
 *     (SD_ERR_*) and the watcher state is unchanged.
 *   - Portable C99; builds under gcc, clang and MSVC.
 */
#ifndef STEPDRIFT_CORE_H
#define STEPDRIFT_CORE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define SD_MAX_STEPS 64

#define SD_OK 0
#define SD_ERR_ARG (-1)      /* NULL pointer, bad count, bad template        */
#define SD_ERR_TIME (-2)     /* timestamp is NaN/Inf or earlier than the last */

typedef enum {
    SD_EV_CYCLE_DONE = 1,
    SD_EV_LATE = 2,
    SD_EV_MISSING = 3,
    SD_EV_OUT_OF_ORDER = 4,
    SD_EV_EXTRA = 5,
    SD_EV_STALLED = 6
} sd_event_kind;

/* One step of the template, in the normal order of the cycle.
 * Step 0 is the anchor that starts a cycle: its driver is -1.
 * Every other step names the earlier step (index < its own) it waits on. */
typedef struct {
    int32_t transition;  /* caller's id of this transition                    */
    int32_t driver;      /* template index of the step it waits on, -1 for 0  */
    double delay;        /* typical time from the driver to this step         */
    double tolerance;    /* allowed extra time; limit = delay + tolerance     */
} sd_step;

typedef struct {
    int32_t kind;        /* sd_event_kind                                     */
    int32_t step;        /* template index the event is about, -1 for EXTRA   */
    int32_t transition;  /* transition id that arrived (EXTRA, OUT_OF_ORDER) or
                            was expected (MISSING, LATE, STALLED)             */
    int32_t expected_step; /* OUT_OF_ORDER: the step that should have come    */
    double measured;     /* LATE/STALLED: time since the driver               */
    double typical;      /* LATE/STALLED: the template's delay                */
    double limit;        /* LATE/STALLED: delay + tolerance                   */
} sd_event;

typedef struct {
    const sd_step *steps;
    int32_t count;
    int32_t in_cycle;        /* 1 while a cycle has started and not finished  */
    int32_t n_seen;
    int32_t first_unseen;    /* first template index neither seen nor skipped */
    int32_t stall_reported;  /* STALLED already issued for this wait          */
    int64_t cycles_done;
    int64_t dropped;         /* events that did not fit the caller's buffer   */
    double last_time;        /* latest timestamp accepted                     */
    double last_step_time;   /* time of the latest step accepted in the cycle */
    int32_t has_time;
    uint8_t seen[SD_MAX_STEPS]; /* 0 pending, 1 seen, 2 skipped (reported)   */
    double time[SD_MAX_STEPS];
} sd_watcher;

/* Check the template and reset the watcher. Returns SD_OK, or SD_ERR_ARG when
 * count is outside 2..SD_MAX_STEPS, steps[0].driver != -1, a later driver is
 * not an earlier index, or a delay/tolerance is negative or not finite. */
int32_t sd_watcher_init(sd_watcher *w, const sd_step *steps, int32_t count);

/* Forget the current cycle (keeps the template and the counters). */
void sd_watcher_reset_cycle(sd_watcher *w);

/* Feed one transition. Writes up to `cap` events to out (out may be NULL when
 * cap is 0) and returns how many events this call produced. One call can
 * produce several, for example MISSING for each skipped step when a new cycle
 * begins. */
int32_t sd_watcher_feed(sd_watcher *w, int32_t transition, double t,
                        sd_event *out, int32_t cap);

/* Ask whether the cycle in progress is stalled at time `now` (no transition
 * needed). Produces at most one STALLED event per wait; returns 0 or 1. */
int32_t sd_watcher_poll(sd_watcher *w, double now, sd_event *out, int32_t cap);

#ifdef __cplusplus
}
#endif

#endif /* STEPDRIFT_CORE_H */

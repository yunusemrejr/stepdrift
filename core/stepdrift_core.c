/* stepdrift_core.c - see stepdrift_core.h for the contract. */
#include "stepdrift_core.h"

static int is_finite(double x) { return (x - x) == 0.0; }

static void emit(sd_watcher *w, sd_event *out, int32_t cap, int32_t *n,
                 int32_t kind, int32_t step, int32_t transition,
                 int32_t expected_step, double measured, double typical,
                 double limit) {
    if (out != NULL && *n < cap) {
        sd_event *e = &out[*n];
        e->kind = kind;
        e->step = step;
        e->transition = transition;
        e->expected_step = expected_step;
        e->measured = measured;
        e->typical = typical;
        e->limit = limit;
    } else {
        w->dropped += 1;
    }
    *n += 1;
}

int32_t sd_watcher_init(sd_watcher *w, const sd_step *steps, int32_t count) {
    int32_t i;
    if (w == NULL || steps == NULL || count < 2 || count > SD_MAX_STEPS) {
        return SD_ERR_ARG;
    }
    if (steps[0].driver != -1) return SD_ERR_ARG;
    for (i = 0; i < count; i++) {
        if (!is_finite(steps[i].delay) || !is_finite(steps[i].tolerance) ||
            steps[i].delay < 0.0 || steps[i].tolerance < 0.0) {
            return SD_ERR_ARG;
        }
        if (i > 0 && (steps[i].driver < 0 || steps[i].driver >= i)) {
            return SD_ERR_ARG;
        }
    }
    w->steps = steps;
    w->count = count;
    w->cycles_done = 0;
    w->dropped = 0;
    w->last_time = 0.0;
    w->has_time = 0;
    sd_watcher_reset_cycle(w);
    return SD_OK;
}

void sd_watcher_reset_cycle(sd_watcher *w) {
    int32_t i;
    if (w == NULL) return;
    w->in_cycle = 0;
    w->n_seen = 0;
    w->first_unseen = 0;
    w->stall_reported = 0;
    w->last_step_time = 0.0;
    for (i = 0; i < SD_MAX_STEPS; i++) {
        w->seen[i] = 0;
        w->time[i] = 0.0;
    }
}

/* Step states in w->seen. */
#define SD_PENDING 0
#define SD_SEEN 1
#define SD_SKIPPED 2 /* a later step arrived first; OUT_OF_ORDER was reported */

static void advance_first_unseen(sd_watcher *w) {
    while (w->first_unseen < w->count && w->seen[w->first_unseen] != SD_PENDING) {
        w->first_unseen += 1;
    }
}

/* Record step j arriving at time t and report LATE / CYCLE_DONE. */
static void accept_step(sd_watcher *w, int32_t j, double t, sd_event *out,
                        int32_t cap, int32_t *n) {
    const sd_step *s = &w->steps[j];
    if (j > 0 && w->seen[s->driver] == SD_SEEN) {
        double measured = t - w->time[s->driver];
        double limit = s->delay + s->tolerance;
        if (measured > limit) {
            emit(w, out, cap, n, SD_EV_LATE, j, s->transition, -1, measured,
                 s->delay, limit);
        }
    }
    w->seen[j] = SD_SEEN;
    w->time[j] = t;
    w->last_step_time = t;
    w->n_seen += 1;
    w->stall_reported = 0;
    advance_first_unseen(w);
    if (w->n_seen == w->count) {
        emit(w, out, cap, n, SD_EV_CYCLE_DONE, -1, -1, -1, t - w->time[0], 0.0,
             0.0);
        w->cycles_done += 1;
        w->in_cycle = 0;
    }
}

static void begin_cycle(sd_watcher *w, double t) {
    int32_t i;
    for (i = 0; i < w->count; i++) {
        w->seen[i] = SD_PENDING;
    }
    w->seen[0] = SD_SEEN;
    w->time[0] = t;
    w->last_step_time = t;
    w->n_seen = 1;
    w->first_unseen = 1;
    w->stall_reported = 0;
    w->in_cycle = 1;
}

int32_t sd_watcher_feed(sd_watcher *w, int32_t transition, double t,
                        sd_event *out, int32_t cap) {
    int32_t n = 0;
    int32_t i;
    int32_t j = -1;
    if (w == NULL || w->steps == NULL || cap < 0 || (cap > 0 && out == NULL)) {
        return SD_ERR_ARG;
    }
    if (!is_finite(t) || (w->has_time && t < w->last_time)) return SD_ERR_TIME;
    w->last_time = t;
    w->has_time = 1;

    if (w->in_cycle) {
        for (i = 1; i < w->count; i++) {
            if (w->seen[i] != SD_SEEN && w->steps[i].transition == transition) {
                j = i;
                break;
            }
        }
    }
    if (j >= 0) {
        /* Steps before j that have not arrived: report each once. */
        for (i = w->first_unseen; i < j; i++) {
            if (w->seen[i] == SD_PENDING) {
                w->seen[i] = SD_SKIPPED;
                emit(w, out, cap, &n, SD_EV_OUT_OF_ORDER, j, transition, i, 0.0,
                     0.0, 0.0);
            }
        }
        accept_step(w, j, t, out, cap, &n);
        return n;
    }
    if (transition == w->steps[0].transition) {
        if (w->in_cycle) {
            for (i = 0; i < w->count; i++) {
                if (w->seen[i] != SD_SEEN) {
                    emit(w, out, cap, &n, SD_EV_MISSING, i,
                         w->steps[i].transition, -1, 0.0, 0.0, 0.0);
                }
            }
        }
        begin_cycle(w, t);
        return n;
    }
    emit(w, out, cap, &n, SD_EV_EXTRA, -1, transition, -1, 0.0, 0.0, 0.0);
    return n;
}

int32_t sd_watcher_poll(sd_watcher *w, double now, sd_event *out, int32_t cap) {
    int32_t n = 0;
    int32_t s;
    double since;
    double limit;
    if (w == NULL || w->steps == NULL || cap < 0 || (cap > 0 && out == NULL)) {
        return SD_ERR_ARG;
    }
    if (!is_finite(now) || (w->has_time && now < w->last_time)) {
        return SD_ERR_TIME;
    }
    if (!w->in_cycle || w->stall_reported) return 0;
    s = w->first_unseen;
    if (s >= w->count) return 0;
    /* If the driver was skipped, measure from the latest step that did arrive. */
    since = now - (w->seen[w->steps[s].driver] == SD_SEEN
                       ? w->time[w->steps[s].driver]
                       : w->last_step_time);
    limit = w->steps[s].delay + w->steps[s].tolerance;
    if (since > limit) {
        emit(w, out, cap, &n, SD_EV_STALLED, s, w->steps[s].transition, -1,
             since, w->steps[s].delay, limit);
        w->stall_reported = 1;
    }
    return n;
}

// Known-answer test of the C watcher and the C++ learning code on planted data.
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <algorithm>
#include <limits>
#include <vector>

#include "../core/stepdrift_core.h"
#include "../ml/stepdrift_ml.h"

static int failures = 0;
#define CHECK(cond)                                                                \
    do {                                                                           \
        if (!(cond)) {                                                             \
            std::fprintf(stderr, "FAIL %s:%d  %s\n", __FILE__, __LINE__, #cond);   \
            failures++;                                                            \
        }                                                                          \
    } while (0)

// Seeded generator (xorshift64*) with a Box-Muller normal: identical on every
// compiler, unlike std::normal_distribution.
struct Rng {
    uint64_t s;
    explicit Rng(uint64_t seed) : s(seed) {}
    double uniform() {
        s ^= s >> 12;
        s ^= s << 25;
        s ^= s >> 27;
        return ((s * 2685821657736338717ULL) >> 11) * (1.0 / 9007199254740992.0);
    }
    double normal() {
        double u = uniform();
        if (u < 1e-12) u = 1e-12;
        return std::sqrt(-2.0 * std::log(u)) * std::cos(6.283185307179586 * uniform());
    }
};

namespace {

// Template position == transition type id.
struct Spec { int driver; double mean; double sd; };
const Spec kSpec[16] = {
    {-1, 0.0, 0.0},   // 0 Conveyor_Run+  (scheduled)
    {0, 3.50, 0.08},  // 1 PartPresent+
    {1, 0.15, 0.01},  // 2 Conveyor_Run-
    {1, 0.30, 0.02},  // 3 Clamp_Cmd+
    {3, 0.25, 0.02},  // 4 CylB_Extend_Cmd+
    {3, 0.70, 0.03},  // 5 Clamp_Closed+
    {4, 0.80, 0.03},  // 6 CylB_Extended+   (drifts 0.80 to 1.15 s)
    {6, 0.30, 0.02},  // 7 Vacuum_On+
    {7, 0.50, 0.02},  // 8 Vacuum_OK+       (jumps)
    {8, 0.25, 0.02},  // 9 CylB_Extend_Cmd-
    {9, 0.70, 0.03},  // 10 CylB_Extended-
    {10, 0.30, 0.02}, // 11 Vacuum_On-
    {11, 0.20, 0.02}, // 12 Clamp_Cmd-
    {11, 0.40, 0.03}, // 13 Vacuum_OK-
    {12, 0.45, 0.03}, // 14 Clamp_Closed-
    {14, 0.60, 0.05}, // 15 PartPresent-
};

const int kCycles = 300;
const int kJumpAt = 200;
const int kMissing[3] = {40, 120, 250};

struct Log {
    std::vector<int32_t> type;
    std::vector<double> t;
};

Log make_log() {
    Rng rng(20261202);
    Log log;
    for (int k = 0; k < kCycles; k++) {
        double when[16];
        const bool last = (k == kCycles - 1);
        when[0] = k * 12.0 + 0.004 * rng.normal();
        const double cyl = 0.80 + 0.35 * k / (kCycles - 2.0);
        const double jump = k >= kJumpAt ? 0.12 : 0.0;
        for (int i = 1; i < 16; i++) {
            double mean = kSpec[i].mean;
            if (i == 6) mean = cyl;
            if (i == 8) mean += jump;
            if (i == 10 && k == 77) mean += 1.5;  // one stuck retract
            when[i] = when[kSpec[i].driver] + mean + kSpec[i].sd * rng.normal();
        }
        std::vector<std::pair<double, int32_t>> ev;
        for (int i = 0; i < 16; i++) {
            if (last && i > 5) continue;
            if (std::find(kMissing, kMissing + 3, k) != kMissing + 3 && (i == 8 || i == 13)) continue;
            ev.emplace_back(when[i], i);
        }
        std::sort(ev.begin(), ev.end());
        for (auto &e : ev) {
            log.t.push_back(e.first);
            log.type.push_back(e.second);
        }
    }
    return log;
}

void test_watcher_scenarios() {
    sd_step steps[4] = {
        {10, -1, 0.0, 0.0},
        {11, 0, 1.0, 0.2},
        {12, 1, 2.0, 0.5},
        {13, 1, 0.5, 0.1},
    };
    sd_watcher w;
    sd_event ev[8];
    CHECK(sd_watcher_init(&w, steps, 4) == SD_OK);

    // A normal cycle; step 3 waits on step 1 and arrives before step 2 is due.
    CHECK(sd_watcher_feed(&w, 10, 0.0, ev, 8) == 0);
    CHECK(sd_watcher_feed(&w, 11, 1.0, ev, 8) == 0);
    CHECK(sd_watcher_feed(&w, 13, 1.5, ev, 8) == 1);  // out of order
    CHECK(ev[0].kind == SD_EV_OUT_OF_ORDER && ev[0].step == 3 && ev[0].expected_step == 2);
    int32_t n = sd_watcher_feed(&w, 12, 3.0, ev, 8);
    CHECK(n == 1 && ev[0].kind == SD_EV_CYCLE_DONE);
    CHECK(w.cycles_done == 1);

    // Late step: 2.8 s after its driver, limit 2.5.
    sd_watcher_feed(&w, 10, 10.0, ev, 8);
    sd_watcher_feed(&w, 11, 11.0, ev, 8);
    n = sd_watcher_feed(&w, 12, 13.8, ev, 8);
    CHECK(n == 1 && ev[0].kind == SD_EV_LATE && ev[0].step == 2);
    CHECK(std::fabs(ev[0].measured - 2.8) < 1e-12 && std::fabs(ev[0].limit - 2.5) < 1e-12);

    // Step 3 never arrives: the next anchor reports it missing.
    n = sd_watcher_feed(&w, 10, 20.0, ev, 8);
    CHECK(n == 1 && ev[0].kind == SD_EV_MISSING && ev[0].step == 3);

    // An unknown transition is EXTRA; poll reports a stall once.
    sd_watcher_feed(&w, 11, 21.0, ev, 8);
    n = sd_watcher_feed(&w, 99, 21.1, ev, 8);
    CHECK(n == 1 && ev[0].kind == SD_EV_EXTRA && ev[0].transition == 99);
    CHECK(sd_watcher_poll(&w, 22.0, ev, 8) == 0);
    CHECK(sd_watcher_poll(&w, 24.0, ev, 8) == 1);
    CHECK(ev[0].kind == SD_EV_STALLED && ev[0].step == 2 && ev[0].transition == 12);
    CHECK(sd_watcher_poll(&w, 30.0, ev, 8) == 0);

    // Bad input: time going back, NaN, infinity, NULLs; state untouched.
    CHECK(sd_watcher_feed(&w, 12, 5.0, ev, 8) == SD_ERR_TIME);
    CHECK(sd_watcher_feed(&w, 12, std::nan(""), ev, 8) == SD_ERR_TIME);
    CHECK(sd_watcher_feed(&w, 12, std::numeric_limits<double>::infinity(), ev, 8) == SD_ERR_TIME);
    CHECK(sd_watcher_feed(nullptr, 12, 40.0, ev, 8) == SD_ERR_ARG);
    CHECK(sd_watcher_feed(&w, 12, 40.0, nullptr, 8) == SD_ERR_ARG);
    CHECK(sd_watcher_poll(&w, 1.0, ev, 8) == SD_ERR_TIME);

    // Events that do not fit the buffer are counted, not written.
    sd_watcher_reset_cycle(&w);
    sd_watcher_feed(&w, 10, 50.0, ev, 8);
    int64_t before = w.dropped;
    n = sd_watcher_feed(&w, 10, 51.0, nullptr, 0);  // MISSING x3
    CHECK(n == 3 && w.dropped == before + 3);

    // Bad templates are refused.
    sd_step bad[3] = {{1, -1, 0.0, 0.0}, {2, 1, 1.0, 0.1}, {3, 0, 1.0, 0.1}};
    CHECK(sd_watcher_init(&w, bad, 3) == SD_ERR_ARG);          // driver of 1 is itself
    bad[1].driver = 0;
    bad[2].delay = std::nan("");
    CHECK(sd_watcher_init(&w, bad, 3) == SD_ERR_ARG);
    bad[2].delay = 1.0;
    bad[0].driver = 0;
    CHECK(sd_watcher_init(&w, bad, 3) == SD_ERR_ARG);
    CHECK(sd_watcher_init(&w, bad, 1) == SD_ERR_ARG);
    CHECK(sd_watcher_init(&w, nullptr, 3) == SD_ERR_ARG);
}

void test_ml_and_replay() {
    const Log log = make_log();
    const size_t n = log.type.size();
    sdml_params p;
    sdml_default_params(&p);
    p.mad_floor = 0.001;

    // 1. anchor
    std::vector<sdml_type_stat> stats(16);
    int32_t anchor = -1;
    CHECK(sdml_choose_anchor(log.type.data(), log.t.data(), n, 16, &p, stats.data(), &anchor) == SDML_OK);
    CHECK(anchor == 0);
    CHECK(stats[0].count == kCycles);
    CHECK(stats[8].count == kCycles - 4);  // three cycles without it, and the stalled one

    std::vector<size_t> bounds(stats[0].count + 1);
    size_t n_cycles = 0;
    CHECK(sdml_cut_cycles(log.type.data(), n, anchor, bounds.data(), bounds.size(), &n_cycles) == SDML_OK);
    CHECK(n_cycles == (size_t)kCycles);
    CHECK(sdml_cut_cycles(log.type.data(), n, anchor, bounds.data(), 5, &n_cycles) == SDML_ERR_CAP);
    CHECK(sdml_cut_cycles(log.type.data(), n, 7 + 100, bounds.data(), bounds.size(), &n_cycles) == SDML_ERR_NODATA);
    CHECK(sdml_cut_cycles(log.type.data(), n, anchor, bounds.data(), bounds.size(), &n_cycles) == SDML_OK);

    // 2. template
    int32_t tmpl[SDML_MAX_TEMPLATE];
    size_t tlen = 0, support = 0;
    std::vector<uint8_t> status(n_cycles);
    CHECK(sdml_learn_template(log.type.data(), n, bounds.data(), n_cycles, tmpl, SDML_MAX_TEMPLATE,
                              &tlen, &support, status.data()) == SDML_OK);
    CHECK(tlen == 16);
    for (int i = 0; i < 16; i++) CHECK(tmpl[i] == i);
    CHECK(support == (size_t)kCycles - 3 - 1);
    int irregular = 0;
    for (size_t k = 0; k < n_cycles; k++) {
        if (status[k] == SDML_CYCLE_IRREGULAR) {
            irregular++;
            CHECK(std::find(kMissing, kMissing + 3, (int)k) != kMissing + 3);
        }
    }
    CHECK(irregular == 3);
    CHECK(status[kCycles - 1] == SDML_CYCLE_INCOMPLETE);
    CHECK(sdml_learn_template(log.type.data(), n, bounds.data(), n_cycles, tmpl, 4, &tlen, &support,
                              status.data()) == SDML_ERR_CAP);

    // 3. timing diagram
    const size_t rows_expected = (size_t)kCycles - 4;
    std::vector<sdml_step> steps(tlen);
    std::vector<double> delays(rows_expected * tlen), durations(rows_expected);
    std::vector<size_t> row_cycle(rows_expected);
    size_t rows = 0;
    CHECK(sdml_learn_steps(log.t.data(), bounds.data(), n_cycles, status.data(), tlen, &p, steps.data(),
                           delays.data(), durations.data(), row_cycle.data(), rows_expected, &rows) == SDML_OK);
    CHECK(rows == rows_expected);
    for (size_t i = 1; i < tlen; i++) {
        if (steps[i].driver != kSpec[i].driver) {
            std::fprintf(stderr, "step %zu: learned driver %d, planted %d\n", i, (int)steps[i].driver, kSpec[i].driver);
        }
        CHECK(steps[i].driver == kSpec[i].driver);
    }
    CHECK(std::fabs(steps[8].median_delay - 0.50) < 0.03);
    size_t short_rows = 0;
    CHECK(sdml_learn_steps(log.t.data(), bounds.data(), n_cycles, status.data(), tlen, &p, steps.data(),
                           delays.data(), durations.data(), row_cycle.data(), 10, &short_rows) == SDML_ERR_CAP);
    CHECK(short_rows == rows_expected);

    // 4. drift: exactly steps 6 (gradual) and 8 (abrupt, near the jump) are slower.
    std::vector<uint8_t> slowed(tlen, 0);
    for (size_t i = 1; i < tlen; i++) {
        sdml_drift_result d;
        CHECK(sdml_drift(delays.data() + i, rows, tlen, &p, &d) == SDML_OK);
        slowed[i] = d.direction == 1;
        if (i == 6) {
            CHECK(d.direction == 1 && !d.abrupt);
            CHECK(d.slope > 0.0 && d.mk_p < 1e-6);
        } else if (i == 8) {
            CHECK(d.direction == 1 && d.abrupt);
            const size_t cycle_at = row_cycle[d.change_row];
            CHECK(cycle_at + 10 >= (size_t)kJumpAt && cycle_at <= (size_t)kJumpAt + 10);
            CHECK(std::fabs((d.level_after - d.level_before) - 0.12) < 0.03);
        } else {
            CHECK(d.direction == 0);
        }
    }
    sdml_drift_result tiny;
    CHECK(sdml_drift(delays.data(), 5, tlen, &p, &tiny) == SDML_ERR_NODATA);
    CHECK(sdml_drift(nullptr, 100, 1, &p, &tiny) == SDML_ERR_ARG);

    // 5. reconcile: parts add up to the total.
    std::vector<uint8_t> on_chain(tlen);
    std::vector<double> change(tlen);
    sdml_reconcile_result rec;
    CHECK(sdml_reconcile(delays.data(), durations.data(), rows, tlen, steps.data(), slowed.data(),
                         on_chain.data(), change.data(), &rec) == SDML_OK);
    CHECK(std::fabs(rec.explained + rec.other_chain_change + rec.median_gap - rec.total_change) < 1e-9);
    CHECK(std::fabs(rec.explained + rec.remainder - rec.total_change) < 1e-9);
    CHECK(rec.total_change > 0.2);
    CHECK(std::fabs(rec.remainder) < 0.1 * rec.total_change);
    CHECK(on_chain[6] && on_chain[8] && !on_chain[13]);

    // 6. long steps: counted per step, ranked by score.
    std::vector<sdml_long> longest(5);
    size_t written = 0, total = 0;
    std::vector<size_t> per_step(tlen);
    CHECK(sdml_long_steps(delays.data(), rows, tlen, steps.data(), &p, longest.data(), longest.size(),
                          &written, &total, per_step.data()) == SDML_OK);
    CHECK(written == std::min<size_t>(5, total));
    CHECK(total >= 1 && per_step[10] >= 1 && per_step[6] == 0);
    CHECK(longest[0].step == 10 && row_cycle[longest[0].row] == 77);  // the planted slow retract
    for (size_t i = 1; i < written; i++) CHECK(longest[i - 1].score >= longest[i].score);

    // Replay the whole log through the C watcher with the learned template.
    std::vector<sd_step> wsteps(tlen);
    for (size_t i = 0; i < tlen; i++) {
        wsteps[i].transition = tmpl[i];
        wsteps[i].driver = steps[i].driver;
        wsteps[i].delay = steps[i].median_delay;
        wsteps[i].tolerance = p.late_mads * steps[i].mad_used;
    }
    sd_watcher w;
    CHECK(sd_watcher_init(&w, wsteps.data(), (int32_t)tlen) == SD_OK);
    int missing = 0, done = 0, extra = 0, order = 0;
    sd_event ev[32];
    for (size_t i = 0; i < n; i++) {
        const int32_t m = sd_watcher_feed(&w, log.type[i], log.t[i], ev, 32);
        CHECK(m >= 0 && m <= 32);
        for (int32_t e = 0; e < m; e++) {
            missing += ev[e].kind == SD_EV_MISSING;
            done += ev[e].kind == SD_EV_CYCLE_DONE;
            extra += ev[e].kind == SD_EV_EXTRA;
            order += ev[e].kind == SD_EV_OUT_OF_ORDER;
        }
    }
    CHECK(done == kCycles - 4);
    CHECK(missing == 6);  // three cycles lack Vacuum_OK+ and Vacuum_OK-
    CHECK(extra == 0);
    CHECK(order == 6);  // in the three short cycles the next step arrives while one is outstanding
    CHECK(w.dropped == 0);
    // Stalled on CylB_Extended+, waiting for its driver CylB_Extend_Cmd+.
    CHECK(sd_watcher_poll(&w, log.t[n - 1] + 0.05, ev, 32) == 0);
    CHECK(sd_watcher_poll(&w, log.t[n - 1] + 20.0, ev, 32) == 1);
    CHECK(ev[0].kind == SD_EV_STALLED && ev[0].transition == 6 && ev[0].step == 6);
    CHECK(wsteps[6].driver == 4);
}

void test_ml_bad_input() {
    sdml_params p;
    sdml_default_params(&p);
    std::vector<sdml_type_stat> stats(2);
    int32_t chosen = 0;
    const int32_t type[3] = {0, 1, 0};
    const double t[3] = {0.0, 1.0, 2.0};
    CHECK(sdml_choose_anchor(type, t, 0, 2, &p, stats.data(), &chosen) == SDML_ERR_NODATA);
    CHECK(sdml_choose_anchor(type, t, 3, 2, &p, stats.data(), &chosen) == SDML_ERR_NODATA);  // fewer than 3 each
    const double back[3] = {2.0, 1.0, 3.0};
    CHECK(sdml_choose_anchor(type, back, 3, 2, &p, stats.data(), &chosen) == SDML_ERR_ARG);
    const double nan3[3] = {0.0, std::nan(""), 3.0};
    CHECK(sdml_choose_anchor(type, nan3, 3, 2, &p, stats.data(), &chosen) == SDML_ERR_ARG);
    const int32_t outside[3] = {0, 5, 0};
    CHECK(sdml_choose_anchor(outside, t, 3, 2, &p, stats.data(), &chosen) == SDML_ERR_ARG);
    CHECK(sdml_choose_anchor(nullptr, t, 3, 2, &p, stats.data(), &chosen) == SDML_ERR_ARG);
    p.alpha = 2.0;
    CHECK(sdml_choose_anchor(type, t, 3, 2, &p, stats.data(), &chosen) == SDML_ERR_ARG);

    // A constant series is not a drift.
    sdml_default_params(&p);
    std::vector<double> flat(60, 1.5);
    sdml_drift_result d;
    CHECK(sdml_drift(flat.data(), flat.size(), 1, &p, &d) == SDML_OK);
    CHECK(d.direction == 0);
}

}  // namespace

int main() {
    test_watcher_scenarios();
    test_ml_and_replay();
    test_ml_bad_input();
    if (failures != 0) {
        std::fprintf(stderr, "%d check(s) failed\n", failures);
        return 1;
    }
    std::printf("all checks passed\n");
    return 0;
}

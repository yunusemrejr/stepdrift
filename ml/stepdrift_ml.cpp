// stepdrift_ml.cpp - see stepdrift_ml.h for the contract.
#include "stepdrift_ml.h"

#include <algorithm>
#include <cmath>
#include <cstring>
#include <limits>
#include <map>
#include <new>
#include <utility>
#include <vector>

#include "plb_stats.h"

namespace {

constexpr size_t kMaxTrendRows = 2000;

// Median and raw MAD through the shared kernels, with one reusable scratch.
class Robust {
public:
    bool median_mad(const double *x, size_t n, double &med, double &mad) {
        if (n == 0) return false;
        scratch_.resize(n);
        if (plb_median(x, n, &med, scratch_.data(), n) != PLB_OK) return false;
        mad = 0.0;
        int st = plb_mad(x, n, &mad, scratch_.data(), n);
        if (st == PLB_ERR_DEGEN) {
            mad = 0.0;  // all deviations are zero: a real MAD of 0
        } else if (st != PLB_OK) {
            return false;
        }
        return true;
    }
    bool median(const double *x, size_t n, double &med) {
        if (n == 0) return false;
        scratch_.resize(n);
        return plb_median(x, n, &med, scratch_.data(), n) == PLB_OK;
    }

private:
    std::vector<double> scratch_;
};

bool is_finite_value(double x) { return std::isfinite(x); }

bool sorted_finite(const double *t, size_t n) {
    for (size_t i = 0; i < n; i++) {
        if (!is_finite_value(t[i])) return false;
        if (i > 0 && t[i] < t[i - 1]) return false;
    }
    return true;
}

int32_t valid_params(const sdml_params *p) {
    if (p == nullptr) return SDML_ERR_ARG;
    if (!(p->count_tolerance >= 0.0) || !(p->alpha > 0.0 && p->alpha < 1.0) ||
        !(p->min_effect_mads >= 0.0) || !(p->late_mads >= 0.0) ||
        !(p->mad_floor >= 0.0) || !is_finite_value(p->mad_floor) || p->min_cycles < 0) {
        return SDML_ERR_ARG;
    }
    return SDML_OK;
}

}  // namespace

extern "C" {

void sdml_default_params(sdml_params *p) {
    if (p == nullptr) return;
    p->count_tolerance = 0.2;
    p->alpha = 0.01;
    p->min_effect_mads = 3.0;
    p->late_mads = 6.0;
    p->mad_floor = 0.0;
    p->min_cycles = 30;
}

// ---------------------------------------------------------------- anchor

int32_t sdml_choose_anchor(const int32_t *type, const double *t, size_t n,
                           int32_t n_types, const sdml_params *p,
                           sdml_type_stat *stats, int32_t *chosen) {
    if (type == nullptr || t == nullptr || stats == nullptr ||
        chosen == nullptr || n_types <= 0 || valid_params(p) != SDML_OK ||
        !sorted_finite(t, n)) {
        return SDML_ERR_ARG;
    }
    try {
        const size_t k = static_cast<size_t>(n_types);
        std::vector<std::vector<double>> gaps(k);
        std::vector<double> last(k, 0.0);
        std::vector<int64_t> count(k, 0);
        std::vector<size_t> first(k, 0);
        for (size_t i = 0; i < n; i++) {
            if (type[i] < 0 || type[i] >= n_types) return SDML_ERR_ARG;
            const size_t ty = static_cast<size_t>(type[i]);
            if (count[ty] == 0) {
                first[ty] = i;
            } else {
                gaps[ty].push_back(t[i] - last[ty]);
            }
            last[ty] = t[i];
            count[ty] += 1;
        }
        Robust robust;
        std::vector<double> counts;
        for (size_t i = 0; i < k; i++) {
            if (count[i] > 0) counts.push_back(static_cast<double>(count[i]));
        }
        if (counts.empty()) return SDML_ERR_NODATA;
        double median_count = 0.0;
        if (!robust.median(counts.data(), counts.size(), median_count)) {
            return SDML_ERR_STATS;
        }
        int32_t best = -1;
        double best_cv = 0.0;
        for (size_t i = 0; i < k; i++) {
            sdml_type_stat &s = stats[i];
            s.count = count[i];
            s.period_median = 0.0;
            s.period_cv = 0.0;
            s.candidate = 0;
            if (!gaps[i].empty()) {
                double med = 0.0;
                if (!robust.median(gaps[i].data(), gaps[i].size(), med)) {
                    return SDML_ERR_STATS;
                }
                s.period_median = med;
            }
            if (count[i] < 3) continue;
            double mean = 0.0;
            double var = 0.0;
            if (plb_mean(gaps[i].data(), gaps[i].size(), &mean) != PLB_OK ||
                plb_variance(gaps[i].data(), gaps[i].size(), 1, &var) != PLB_OK) {
                return SDML_ERR_STATS;
            }
            s.period_cv = mean > 0.0 ? std::sqrt(var) / mean
                                     : std::numeric_limits<double>::infinity();
            const double dev = std::fabs(static_cast<double>(count[i]) - median_count);
            if (dev <= p->count_tolerance * median_count) {
                s.candidate = 1;
                if (best < 0 || s.period_cv < best_cv ||
                    (s.period_cv == best_cv && first[i] < first[static_cast<size_t>(best)])) {
                    best = static_cast<int32_t>(i);
                    best_cv = s.period_cv;
                }
            }
        }
        if (best < 0) return SDML_ERR_NODATA;
        *chosen = best;
        return SDML_OK;
    } catch (const std::bad_alloc &) {
        return SDML_ERR_ALLOC;
    }
}

int32_t sdml_cut_cycles(const int32_t *type, size_t n, int32_t anchor,
                        size_t *bounds, size_t bounds_cap, size_t *n_cycles) {
    if (type == nullptr || bounds == nullptr || n_cycles == nullptr) {
        return SDML_ERR_ARG;
    }
    size_t c = 0;
    for (size_t i = 0; i < n; i++) {
        if (type[i] != anchor) continue;
        if (c + 1 >= bounds_cap) {
            *n_cycles = 0;
            return SDML_ERR_CAP;
        }
        bounds[c++] = i;
    }
    if (c == 0) return SDML_ERR_NODATA;
    bounds[c] = n;
    *n_cycles = c;
    return SDML_OK;
}

// -------------------------------------------------------------- template

int32_t sdml_learn_template(const int32_t *type, size_t n, const size_t *bounds,
                            size_t n_cycles, int32_t *tmpl, size_t tmpl_cap,
                            size_t *tmpl_len, size_t *support, uint8_t *status) {
    if (type == nullptr || bounds == nullptr || tmpl == nullptr ||
        tmpl_len == nullptr || support == nullptr || status == nullptr) {
        return SDML_ERR_ARG;
    }
    if (n_cycles == 0) return SDML_ERR_NODATA;
    if (bounds[n_cycles] != n) return SDML_ERR_ARG;
    for (size_t k = 0; k < n_cycles; k++) {
        if (bounds[k] >= bounds[k + 1]) return SDML_ERR_ARG;
    }
    try {
        using Signature = std::vector<int32_t>;
        std::map<Signature, std::pair<size_t, size_t>> votes;  // count, first cycle
        const size_t voters = n_cycles >= 3 ? n_cycles - 1 : n_cycles;
        for (size_t k = 0; k < voters; k++) {
            Signature s(type + bounds[k], type + bounds[k + 1]);
            auto it = votes.find(s);
            if (it == votes.end()) {
                votes.emplace(std::move(s), std::make_pair(size_t{1}, k));
            } else {
                it->second.first += 1;
            }
        }
        const Signature *best = nullptr;
        std::pair<size_t, size_t> best_vote{0, 0};
        for (const auto &kv : votes) {
            if (best == nullptr || kv.second.first > best_vote.first ||
                (kv.second.first == best_vote.first && kv.second.second < best_vote.second)) {
                best = &kv.first;
                best_vote = kv.second;
            }
        }
        if (best == nullptr || best->size() < 2) return SDML_ERR_NODATA;
        if (best->size() > tmpl_cap) return SDML_ERR_CAP;
        std::copy(best->begin(), best->end(), tmpl);
        *tmpl_len = best->size();
        size_t same = 0;
        for (size_t k = 0; k < n_cycles; k++) {
            const size_t len = bounds[k + 1] - bounds[k];
            const int32_t *c = type + bounds[k];
            const bool equal = len == best->size() && std::equal(best->begin(), best->end(), c);
            if (equal) {
                status[k] = SDML_CYCLE_REGULAR;
                same += 1;
            } else if (k + 1 == n_cycles && len < best->size() &&
                       std::equal(c, c + len, best->begin())) {
                status[k] = SDML_CYCLE_INCOMPLETE;
            } else {
                status[k] = SDML_CYCLE_IRREGULAR;
            }
        }
        *support = same;
        return SDML_OK;
    } catch (const std::bad_alloc &) {
        return SDML_ERR_ALLOC;
    }
}

// ------------------------------------------------------- timing diagram

int32_t sdml_learn_steps(const double *t, const size_t *bounds, size_t n_cycles,
                         const uint8_t *status, size_t tmpl_len,
                         const sdml_params *p, sdml_step *steps, double *delays,
                         double *durations, size_t *row_cycle, size_t row_cap,
                         size_t *n_rows) {
    if (t == nullptr || bounds == nullptr || status == nullptr ||
        steps == nullptr || delays == nullptr || durations == nullptr ||
        row_cycle == nullptr || n_rows == nullptr || valid_params(p) != SDML_OK ||
        tmpl_len < 2 || tmpl_len > SDML_MAX_TEMPLATE) {
        return SDML_ERR_ARG;
    }
    size_t rows = 0;
    for (size_t k = 0; k < n_cycles; k++) {
        if (status[k] == SDML_CYCLE_REGULAR) rows++;
    }
    *n_rows = rows;
    if (rows < 3) return SDML_ERR_NODATA;
    if (rows > row_cap) return SDML_ERR_CAP;
    try {
        // times[i * rows + r]: time of template step i in regular row r.
        std::vector<double> times(tmpl_len * rows);
        size_t r = 0;
        for (size_t k = 0; k < n_cycles; k++) {
            if (status[k] != SDML_CYCLE_REGULAR) continue;
            if (bounds[k + 1] - bounds[k] != tmpl_len) return SDML_ERR_ARG;
            for (size_t i = 0; i < tmpl_len; i++) {
                times[i * rows + r] = t[bounds[k] + i];
            }
            row_cycle[r] = k;
            durations[r] = t[bounds[k] + tmpl_len - 1] - t[bounds[k]];
            r++;
        }
        Robust robust;
        std::vector<double> d(rows);
        std::vector<double> dd(rows - 1);
        steps[0] = sdml_step{-1, 0.0, 0.0, 0.0, 0.0};
        for (size_t i = 0; i < rows; i++) delays[i * tmpl_len] = 0.0;
        for (size_t i = 1; i < tmpl_len; i++) {
            int32_t best = -1;
            double best_rank = 0.0;
            double best_med = 0.0;
            double best_mad = 0.0;
            double best_diff = 0.0;
            for (size_t j = 0; j < i; j++) {
                for (size_t row = 0; row < rows; row++) {
                    d[row] = times[i * rows + row] - times[j * rows + row];
                }
                double med = 0.0;
                double mad = 0.0;
                if (!robust.median_mad(d.data(), rows, med, mad)) return SDML_ERR_STATS;
                // Rank by the spread of cycle-to-cycle differences: a slow drift or
                // a jump in the delay adds the same amount to every candidate, and
                // differences remove it, leaving only the candidate's own jitter.
                for (size_t row = 1; row < rows; row++) dd[row - 1] = d[row] - d[row - 1];
                double dmed = 0.0;
                double dmad = 0.0;
                if (!robust.median_mad(dd.data(), rows - 1, dmed, dmad)) return SDML_ERR_STATS;
                const double rank = std::max(dmad, p->mad_floor);
                // Later j is nearer in time: it wins ties.
                if (best < 0 || rank <= best_rank + 1e-12 + 1e-9 * best_rank) {
                    best = static_cast<int32_t>(j);
                    best_rank = rank;
                    best_med = med;
                    best_mad = mad;
                    best_diff = dmad;
                }
            }
            steps[i] = sdml_step{best, best_med, best_mad, std::max(best_mad, p->mad_floor), best_diff};
            const size_t j = static_cast<size_t>(best);
            for (size_t row = 0; row < rows; row++) {
                delays[row * tmpl_len + i] = times[i * rows + row] - times[j * rows + row];
            }
        }
        return SDML_OK;
    } catch (const std::bad_alloc &) {
        return SDML_ERR_ALLOC;
    }
}

// ----------------------------------------------------------------- drift

int32_t sdml_drift(const double *y, size_t n, size_t stride,
                   const sdml_params *p, sdml_drift_result *out) {
    if (y == nullptr || out == nullptr || stride == 0 || valid_params(p) != SDML_OK) {
        return SDML_ERR_ARG;
    }
    const size_t need = std::max<size_t>(static_cast<size_t>(p->min_cycles), 9);
    if (n < need) return SDML_ERR_NODATA;
    try {
        std::vector<double> v(n);
        for (size_t i = 0; i < n; i++) {
            v[i] = y[i * stride];
            if (!is_finite_value(v[i])) return SDML_ERR_ARG;
        }
        Robust robust;
        const size_t third = n / 3;
        double early_med = 0.0, early_mad = 0.0, late_med = 0.0, late_mad = 0.0;
        if (!robust.median_mad(v.data(), third, early_med, early_mad) ||
            !robust.median_mad(v.data() + (n - third), third, late_med, late_mad)) {
            return SDML_ERR_STATS;
        }
        sdml_drift_result r{};
        r.early_median = early_med;
        r.late_median = late_med;
        r.early_mad = std::max(early_mad, p->mad_floor);
        r.delta = late_med - early_med;
        r.effect_mads = r.early_mad > 0.0 ? std::fabs(r.delta) / r.early_mad
                                          : (r.delta != 0.0 ? std::numeric_limits<double>::infinity() : 0.0);

        // Trend tests on at most kMaxTrendRows evenly spaced rows.
        const size_t m = std::min(n, kMaxTrendRows);
        std::vector<double> sx(m), sy(m);
        for (size_t i = 0; i < m; i++) {
            const size_t row = (m == n) ? i : (i * n) / m;
            sx[i] = static_cast<double>(row);
            sy[i] = v[row];
        }
        r.sampled = m < n ? 1 : 0;
        // m values plus every pairwise slope for Theil-Sen, 2m for Mann-Kendall;
        // m is at most kMaxTrendRows, so the product cannot overflow.
        std::vector<double> scratch(std::max(m + m * (m - 1) / 2, plb_mann_kendall_scratch(m)));
        plb_senfit sen{};
        if (plb_theil_sen(sx.data(), sy.data(), m, &sen, scratch.data(), scratch.size()) != PLB_OK) {
            return SDML_ERR_STATS;
        }
        plb_mann_kendall_result mk{};
        const int mk_status = plb_mann_kendall(sy.data(), m, &mk, scratch.data(), scratch.size());
        if (mk_status == PLB_ERR_DEGEN) {
            mk = plb_mann_kendall_result{};  // constant series: no trend
            mk.p_value = 1.0;
        } else if (mk_status != PLB_OK) {
            return SDML_ERR_STATS;
        }
        r.slope = sen.slope;
        r.intercept = sen.intercept;
        r.mk_z = mk.z;
        r.mk_p = mk.p_value;
        r.mk_tau = mk.tau;

        // CUSUM change point over all rows.
        double mean = 0.0;
        if (plb_mean(v.data(), n, &mean) != PLB_OK) return SDML_ERR_STATS;
        double cum = 0.0, peak = -1.0;
        size_t peak_at = 0;
        for (size_t i = 0; i + 1 < n; i++) {
            cum += v[i] - mean;
            if (std::fabs(cum) > peak) {
                peak = std::fabs(cum);
                peak_at = i;
            }
        }
        r.change_row = peak_at + 1;
        if (!robust.median(v.data(), r.change_row, r.level_before) ||
            !robust.median(v.data() + r.change_row, n - r.change_row, r.level_after)) {
            return SDML_ERR_STATS;
        }

        // Shape: does a two-level step explain the rows better than a line?
        double sad_line = 0.0, sad_step = 0.0;
        for (size_t i = 0; i < n; i++) {
            sad_line += std::fabs(v[i] - (r.intercept + r.slope * static_cast<double>(i)));
            sad_step += std::fabs(v[i] - (i < r.change_row ? r.level_before : r.level_after));
        }
        r.abrupt = sad_step < sad_line ? 1 : 0;

        r.direction = 0;
        if (r.mk_p < p->alpha && r.effect_mads > p->min_effect_mads && r.delta != 0.0) {
            r.direction = r.delta > 0.0 ? 1 : -1;
        }
        *out = r;
        return SDML_OK;
    } catch (const std::bad_alloc &) {
        return SDML_ERR_ALLOC;
    }
}

// ------------------------------------------------------------- reconcile

int32_t sdml_reconcile(const double *delays, const double *durations,
                       size_t n_rows, size_t tmpl_len, const sdml_step *steps,
                       const uint8_t *slowed, uint8_t *on_chain,
                       double *step_change, sdml_reconcile_result *out) {
    if (delays == nullptr || durations == nullptr || steps == nullptr ||
        slowed == nullptr || on_chain == nullptr || step_change == nullptr ||
        out == nullptr || tmpl_len < 2 || tmpl_len > SDML_MAX_TEMPLATE) {
        return SDML_ERR_ARG;
    }
    const size_t third = n_rows / 3;
    if (third < 1) return SDML_ERR_NODATA;
    try {
        Robust robust;
        std::vector<double> col(n_rows);
        for (size_t i = 0; i < tmpl_len; i++) {
            on_chain[i] = 0;
            step_change[i] = 0.0;
        }
        for (size_t i = 1; i < tmpl_len; i++) {
            for (size_t r = 0; r < n_rows; r++) col[r] = delays[r * tmpl_len + i];
            double early = 0.0, late = 0.0;
            if (!robust.median(col.data(), third, early) ||
                !robust.median(col.data() + (n_rows - third), third, late)) {
                return SDML_ERR_STATS;
            }
            step_change[i] = late - early;
        }
        // Walk from the last step back to the anchor through the drivers.
        size_t i = tmpl_len - 1;
        while (i > 0) {
            on_chain[i] = 1;
            const int32_t d = steps[i].driver;
            if (d < 0 || static_cast<size_t>(d) >= i) return SDML_ERR_ARG;
            i = static_cast<size_t>(d);
        }
        on_chain[0] = 1;

        sdml_reconcile_result r{};
        double early = 0.0, late = 0.0;
        if (!robust.median(durations, third, early) ||
            !robust.median(durations + (n_rows - third), third, late)) {
            return SDML_ERR_STATS;
        }
        r.early_median = early;
        r.late_median = late;
        r.total_change = late - early;
        for (size_t s = 1; s < tmpl_len; s++) {
            if (!on_chain[s]) continue;
            r.chain_change += step_change[s];
            if (slowed[s]) r.explained += step_change[s];
        }
        r.other_chain_change = r.chain_change - r.explained;
        r.median_gap = r.total_change - r.chain_change;
        r.remainder = r.total_change - r.explained;
        *out = r;
        return SDML_OK;
    } catch (const std::bad_alloc &) {
        return SDML_ERR_ALLOC;
    }
}

// ----------------------------------------------------------- long steps

int32_t sdml_long_steps(const double *delays, size_t n_rows, size_t tmpl_len,
                        const sdml_step *steps, const sdml_params *p,
                        sdml_long *out, size_t cap, size_t *n_written,
                        size_t *n_total, size_t *per_step_counts) {
    if (delays == nullptr || steps == nullptr || n_written == nullptr ||
        n_total == nullptr || per_step_counts == nullptr ||
        (cap > 0 && out == nullptr) || valid_params(p) != SDML_OK ||
        tmpl_len < 2 || tmpl_len > SDML_MAX_TEMPLATE) {
        return SDML_ERR_ARG;
    }
    try {
        std::vector<sdml_long> all;
        for (size_t i = 0; i < tmpl_len; i++) per_step_counts[i] = 0;
        for (size_t i = 1; i < tmpl_len; i++) {
            const double used = steps[i].mad_used;
            const double limit = steps[i].median_delay + p->late_mads * used;
            for (size_t r = 0; r < n_rows; r++) {
                const double d = delays[r * tmpl_len + i];
                if (d > limit) {
                    per_step_counts[i] += 1;
                    const double score = used > 0.0 ? (d - steps[i].median_delay) / used
                                                    : std::numeric_limits<double>::infinity();
                    all.push_back(sdml_long{r, i, d, limit, score});
                }
            }
        }
        *n_total = all.size();
        const size_t keep = std::min(cap, all.size());
        std::partial_sort(all.begin(), all.begin() + static_cast<std::ptrdiff_t>(keep), all.end(),
                          [](const sdml_long &a, const sdml_long &b) {
                              if (a.score != b.score) return a.score > b.score;
                              if (a.row != b.row) return a.row < b.row;
                              return a.step < b.step;
                          });
        for (size_t i = 0; i < keep; i++) out[i] = all[i];
        *n_written = keep;
        return SDML_OK;
    } catch (const std::bad_alloc &) {
        return SDML_ERR_ALLOC;
    }
}

}  // extern "C"

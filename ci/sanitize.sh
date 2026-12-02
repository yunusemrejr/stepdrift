#!/usr/bin/env bash
# Build tests/kernel_test.cpp with AddressSanitizer and UndefinedBehaviorSanitizer
# and run it. Exit code 0 means every known-answer check passed and neither
# sanitizer reported anything.
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
kit="${PLANTBENCH_DIR:-$root/../plantbench}"
work="$(mktemp -d "${TMPDIR:-/tmp}/stepdrift-san.XXXXXXXX")"
trap 'rm -rf "$work"' EXIT
flags=(-Wall -Wextra -fsanitize=address,undefined -fno-sanitize-recover=all -fno-omit-frame-pointer -g)

# Warnings are errors for this repo's code; the shared plantbench sources have
# their own checks.
objs=()
obj="$work/stepdrift_core.o"
clang -std=c99 -Werror "${flags[@]}" -c "$root/core/stepdrift_core.c" -o "$obj"
objs+=("$obj")
for src in "$kit"/csrc/*.c; do
    obj="$work/kit-$(basename "$src").o"
    clang -std=c99 "${flags[@]}" -I"$kit/include" -c "$src" -o "$obj"
    objs+=("$obj")
done
clang++ -std=c++17 -Werror "${flags[@]}" -I"$kit/include" "${objs[@]}" \
    "$root/ml/stepdrift_ml.cpp" "$root/tests/kernel_test.cpp" -o "$work/kernel_test"
"$work/kernel_test"
printf '%s\n' 'kernel sanitizer tests passed'

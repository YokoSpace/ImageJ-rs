#!/usr/bin/env bash
# These debug-only tests require a macOS WindowServer session.
set -euo pipefail
cd "$(dirname "$0")/.."
out=verification/evidence/macos
mkdir -p "$out"

run_case() {
    local suite=$1 name=$2
    local log="$out/$name.log"
    echo "Running $suite::$name"
    cargo test --locked --color never -p ij-app --test "$suite" -- "$name" --exact --show-output 2>&1 | tee "$log"
    if ! grep -Fxq "test $name ... ok" "$log" ||
       ! grep -Eq '^test result: ok\. 1 passed; 0 failed; 0 ignored;' "$log"; then
        echo "Expected one passing test for $suite::$name" >&2
        return 1
    fi
    echo "MACOS_TEST_OK $suite::$name (1 passed)"
}
run_case macos_termination_test existing_delegate_imp_is_preserved_and_chained
run_case macos_termination_test macos_objective_c_delegate_method_injection_and_call
run_case native_menu_spec_test native_appkit_menu_and_unsaved_quit_smoke

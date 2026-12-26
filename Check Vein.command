#!/bin/bash
# Tests Vein on this Mac and with a few sites. The results go into the folder `logs` next to this file.
cd "$(dirname "$0")" || exit 1
export PATH="$HOME/.cargo/bin:$HOME/.bun/bin:/opt/homebrew/bin:$PATH"
python3 tests/check.py
echo
echo "All done. You can close this window."

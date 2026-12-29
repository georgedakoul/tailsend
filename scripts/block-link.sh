#!/usr/bin/env bash
# Switches off the short link of a reported share, for good. Its sender can no longer renew it, and
# visitors see that the share is not open.
#   scripts/block-link.sh 'https://tailsend.koulouris.dev/#<code>'
set -euo pipefail
cd "$(dirname "$0")/.."
code=${1##*#}
code=${code#@}
[[ $code =~ ^[1-9A-HJ-NP-Za-km-z]{10}$ ]] || { echo "This is not a short link: $1" >&2; exit 1; }
# The same derivation as Code::locker in crates/core/src/link.rs.
id=$(python3 -c '
import hashlib, sys
print(hashlib.pbkdf2_hmac("sha256", sys.argv[1].encode(), b"tailsend short link v1", 100_000, 48)[:16].hex())' "$code")
npx -y wrangler@latest kv key put "$id" blocked --metadata '{"owner":"blocked"}' --binding LINKS --remote

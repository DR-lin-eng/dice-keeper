#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir "$work/scripts"
cp scripts/init-env.sh "$work/scripts/"
cp .env.example "$work/"
cd "$work"
sh scripts/init-env.sh
test "$(ls -l .env | cut -c 1-10)" = "-rw-------"
grep -Eq '^POSTGRES_PASSWORD=[a-f0-9]{48}$' .env
grep -Eq '^DICE_SESSION_SECRET=[a-f0-9]{64}$' .env
test "$(sed -n 's/^DICE_MASTER_KEY=//p' .env | openssl base64 -d | wc -c)" -eq 32
cp .env original
if sh scripts/init-env.sh; then exit 1; fi
cmp .env original

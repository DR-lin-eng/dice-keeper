#!/bin/sh
# Generate local Compose credentials once, never overwrite an existing installation.
set -eu
cd "$(dirname "$0")/.."
umask 077
if [ -e .env ] || [ -L .env ]; then
  echo 'An .env file already exists. Keeping it unchanged.' >&2
  exit 1
fi
command -v openssl >/dev/null || { echo 'Install OpenSSL first.' >&2; exit 1; }
password=$(openssl rand -hex 24)
session=$(openssl rand -hex 32)
master=$(openssl rand -base64 32)
tmp=$(mktemp .env.tmp.XXXXXXXX)
trap 'rm -f "$tmp"' EXIT
trap 'exit 1' HUP INT TERM
while IFS= read -r line; do
  case "$line" in
    POSTGRES_PASSWORD=*) printf 'POSTGRES_PASSWORD=%s\n' "$password" ;;
    DICE_SESSION_SECRET=*) printf 'DICE_SESSION_SECRET=%s\n' "$session" ;;
    DICE_MASTER_KEY=*) printf 'DICE_MASTER_KEY=%s\n' "$master" ;;
    \#*) continue ;;
    *) printf '%s\n' "$line" ;;
  esac
done < .env.example > "$tmp"
ln "$tmp" .env
echo 'Created .env. Keep an encrypted backup with your database backups.'

#!/bin/sh
set -eu

secret_dir=${DICE_MANAGED_SECRET_DIR:-/run/dice-secrets}
case "$secret_dir" in
  /*) ;;
  *) echo "DICE_MANAGED_SECRET_DIR must be an absolute path" >&2; exit 1 ;;
esac
if [ "$secret_dir" = / ]; then
  echo "DICE_MANAGED_SECRET_DIR cannot be the filesystem root" >&2
  exit 1
fi

umask 077
mkdir -p "$secret_dir"
chmod 0755 "$secret_dir"

valid_secret() {
  path=$1
  [ -f "$path" ] && [ ! -L "$path" ] || return 1
  size=$(wc -c <"$path" | tr -d ' ')
  [ "$size" -ge 24 ] && [ "$size" -le 513 ] || return 1
  value=$(cat "$path")
  [ "${#value}" -ge 24 ] && [ "${#value}" -le 512 ] || return 1
  ! LC_ALL=C grep -q '[^ -~]' "$path"
}

ensure_secret() {
  name=$1
  target="$secret_dir/$name"
  if valid_secret "$target"; then
    chmod 0444 "$target"
    return
  fi
  temporary="$target.new.$$"
  trap 'rm -f "$temporary"' EXIT HUP INT TERM
  value=$(od -An -N32 -tx1 /dev/urandom | tr -d ' \n')
  [ "${#value}" -eq 64 ] || { echo "failed to generate $name" >&2; exit 1; }
  printf '%s\n' "$value" >"$temporary"
  chmod 0444 "$temporary"
  mv -f "$temporary" "$target"
  trap - EXIT HUP INT TERM
}

ensure_secret onebot-token
ensure_secret napcat-webui-token
echo "managed QQ secrets are ready"

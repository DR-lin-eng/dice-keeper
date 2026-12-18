#!/usr/bin/env bash
set -euo pipefail

read_secret() {
  local direct=$1
  local path=$2
  if [[ -n $direct ]]; then
    printf '%s' "$direct"
    return
  fi
  if [[ -z $path || ! -f $path || -L $path ]]; then
    return
  fi
  local size
  size=$(wc -c <"$path")
  if ((size > 4096)); then
    echo "secret file is unexpectedly large: $path" >&2
    return 1
  fi
  cat "$path"
}

onebot_token=$(read_secret "${ONEBOT_ACCESS_TOKEN:-}" "${ONEBOT_ACCESS_TOKEN_FILE:-}")
webui_token=$(read_secret "${NAPCAT_WEBUI_TOKEN:-}" "${NAPCAT_WEBUI_TOKEN_FILE:-}")
webui_token=${webui_token:-$onebot_token}
reverse_url=${NAPCAT_REVERSE_WS_URL:-ws://app:8080/integrations/onebot/v11/ws?managed=1}
config_dir=${DICE_NAPCAT_CONFIG_DIR:-/app/napcat/config}

validate_token() {
  local name=$1
  local value=$2
  if ((${#value} < 24 || ${#value} > 512)) || LC_ALL=C grep -q '[^ -~]' <<<"$value"; then
    echo "$name must contain 24-512 printable ASCII characters" >&2
    return 1
  fi
}

validate_token ONEBOT_ACCESS_TOKEN "$onebot_token"
validate_token NAPCAT_WEBUI_TOKEN "$webui_token"
if ((${#reverse_url} > 2048)) \
  || [[ ! $reverse_url =~ ^wss?:// ]] \
  || [[ $reverse_url == *[' @#']* ]] \
  || LC_ALL=C grep -q '[^ -~]' <<<"$reverse_url"; then
  echo "NAPCAT_REVERSE_WS_URL must be a bounded WS(S) URL without credentials" >&2
  exit 1
fi
if [[ $config_dir != /* || $config_dir == / ]]; then
  echo "DICE_NAPCAT_CONFIG_DIR must be a non-root absolute path" >&2
  exit 1
fi

mkdir -p "$config_dir"
onebot_json=$(jq -n \
  --arg url "$reverse_url" \
  --arg token "$onebot_token" \
  '{
    network: {
      httpServers: [],
      httpSseServers: [],
      httpClients: [],
      websocketServers: [],
      websocketClients: [{
        name: "dice-keeper-managed",
        enable: true,
        url: $url,
        messagePostFormat: "array",
        reportSelfMessage: false,
        reconnectInterval: 5000,
        token: $token,
        debug: false,
        heartInterval: 30000,
        verifyCertificate: true
      }],
      plugins: []
    },
    musicSignUrl: "",
    enableLocalFile2Url: true,
    parseMultMsg: false,
    imageDownloadProxy: "",
    timeout: {
      baseTimeout: 10000,
      uploadSpeedKBps: 256,
      downloadSpeedKBps: 256,
      maxTimeout: 1800000
    }
  }')
webui_json=$(jq -n \
  --arg token "$webui_token" \
  '{host:"0.0.0.0",prefix:"",port:6099,token:$token,loginRate:12,disableWebUI:false}')

write_json_atomic() {
  local target=$1
  local content=$2
  local temporary
  temporary=$(mktemp "${target}.XXXXXX")
  chmod 600 "$temporary"
  printf '%s\n' "$content" >"$temporary"
  mv -f "$temporary" "$target"
}

write_json_atomic "$config_dir/onebot11.json" "$onebot_json"
shopt -s nullglob
for account_config in "$config_dir"/onebot11_[0-9]*.json; do
  [[ ${account_config##*/} =~ ^onebot11_[0-9]+\.json$ ]] || continue
  write_json_atomic "$account_config" "$onebot_json"
done
write_json_atomic "$config_dir/webui.json" "$webui_json"

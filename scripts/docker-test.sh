#!/usr/bin/env bash
set -euo pipefail

server_pid=""
server_log=/tmp/dice-server.log
qq_permission_headers="/tmp/qq-permission-headers.$$"
qq_permission_body="/tmp/qq-permission-body.$$"

cleanup() {
  status=$?
  if [[ $status -ne 0 && -f "$server_log" ]]; then
    echo "dice-server log (failure):" >&2
    tail -n 200 "$server_log" >&2
  fi
  if [[ -n "$server_pid" ]]; then
    kill "$server_pid" 2>/dev/null || true
    wait "$server_pid" 2>/dev/null || true
  fi
  rm -f "$qq_permission_headers" "$qq_permission_body"
}
trap cleanup EXIT

expect_status() {
  expected=$1
  shift
  actual=$(curl -sS -o /dev/null -w '%{http_code}' "$@")
  if [[ "$actual" != "$expected" ]]; then
    echo "expected HTTP $expected, got $actual: curl $*" >&2
    return 1
  fi
}

cargo fmt --all --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
node scripts/napcat-managed-config.test.mjs
node scripts/init-managed-qq-secrets.test.mjs

npm --prefix frontend run typecheck
npm --prefix frontend run test
npm --prefix frontend run build

curl -fsS http://ai-mock:8091/health >/dev/null
ai_json=$(curl -fsS -X POST -H 'content-type: application/json' -d '{"model":"mock-kp"}' http://ai-mock:8091/v1/chat/completions)
grep -Fq '数值变化仍需 KP 确认' <<<"$ai_json"
ai_stream=$(curl -fsS -N -X POST -H 'content-type: application/json' -d '{"model":"mock-kp","stream":true}' http://ai-mock:8091/v1/chat/completions)
grep -Fq 'text' <<<"$ai_stream" || grep -Fq 'delta' <<<"$ai_stream"
grep -Fq 'data: [DONE]' <<<"$ai_stream"
expect_status 429 -X POST -H 'content-type: application/json' -d '{"model":"mock-rate-limit"}' http://ai-mock:8091/v1/chat/completions
expect_status 503 -X POST -H 'content-type: application/json' -d '{"model":"mock-server-error"}' http://ai-mock:8091/v1/chat/completions

curl -fsS http://qq-mock:8092/health >/dev/null
qq_token=$(curl -fsS -X POST -H 'content-type: application/json' -d '{"appId":"mock","clientSecret":"mock"}' http://qq-mock:8092/app/getAppAccessToken)
grep -Fq 'mock-access-token' <<<"$qq_token"
qq_gateway=$(curl -fsS http://qq-mock:8092/gateway)
grep -Fq 'ws://qq-mock:8093/gateway' <<<"$qq_gateway"
qq_active_message=$(curl -fsS -X POST \
  -H 'authorization: QQBot mock-access-token' \
  -H 'x-union-appid: mock' \
  -H 'content-type: application/json' \
  -d '{"content":"mock active message","msg_type":0}' \
  http://qq-mock:8092/v2/groups/mock-group/messages)
grep -Fq 'mock-message-id' <<<"$qq_active_message"
qq_passive_message=$(curl -fsS -X POST \
  -H 'authorization: QQBot mock-access-token' \
  -H 'x-union-appid: mock' \
  -H 'content-type: application/json' \
  -d '{"content":"mock passive message","msg_type":0,"msg_id":"mock-source-message","msg_seq":1}' \
  http://qq-mock:8092/v2/groups/mock-group/messages)
grep -Fq 'mock-message-id' <<<"$qq_passive_message"
qq_media_upload=$(curl -fsS -X POST \
  -H 'authorization: QQBot mock-access-token' \
  -H 'x-union-appid: mock' \
  -H 'content-type: application/json' \
  -d '{"file_type":1,"file_data":"iVBORw0KGgo=","srv_send_msg":false}' \
  http://qq-mock:8092/v2/groups/mock-group/files)
grep -Fq 'mock-file-info' <<<"$qq_media_upload"
qq_media_message=$(curl -fsS -X POST \
  -H 'authorization: QQBot mock-access-token' \
  -H 'x-union-appid: mock' \
  -H 'content-type: application/json' \
  -d '{"content":" ","msg_type":7,"media":{"file_info":"mock-file-info"},"msg_id":"mock-source-message","msg_seq":2}' \
  http://qq-mock:8092/v2/groups/mock-group/messages)
grep -Fq 'mock-message-id' <<<"$qq_media_message"
qq_permission_status=$(curl -sS -D "$qq_permission_headers" -o "$qq_permission_body" -w '%{http_code}' -X POST \
  -H 'authorization: QQBot mock-access-token' \
  -H 'x-union-appid: mock' \
  -H 'content-type: application/json' \
  -d '{"content":"mock denied message","msg_type":0}' \
  http://qq-mock:8092/v2/groups/permission-denied/messages)
[[ "$qq_permission_status" == "400" ]]
grep -Fiq 'x-tps-trace-id: mock-trace' "$qq_permission_headers"
grep -Fq '"err_code":40034105' "$qq_permission_body"
grep -Fq '"message":"主动消息发送失败，无权限"' "$qq_permission_body"
grep -Fq '"trace_id":"mock-trace"' "$qq_permission_body"
expect_status 429 'http://qq-mock:8092/gateway?scenario=rate-limit'
expect_status 503 'http://qq-mock:8092/gateway?scenario=server-error'
node scripts/check-qq-gateway.mjs

cargo build --locked -p dice-server
target/debug/dice-server >"$server_log" 2>&1 &
server_pid=$!

ready=false
for _ in {1..60}; do
  if curl -fsS http://127.0.0.1:8080/api/v1/health/ready >/dev/null; then
    ready=true
    break
  fi
  if ! kill -0 "$server_pid" 2>/dev/null; then
    cat "$server_log"
    exit 1
  fi
  sleep 1
done

if [[ "$ready" != true ]]; then
  echo "dice-server did not become ready within 60 seconds" >&2
  exit 1
fi

npm --prefix frontend run e2e

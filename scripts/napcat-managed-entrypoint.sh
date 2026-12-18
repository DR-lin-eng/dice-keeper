#!/usr/bin/env bash
set -euo pipefail

cd /app
bash /opt/dice-keeper/napcat-managed-config.sh
exec bash /app/entrypoint.sh

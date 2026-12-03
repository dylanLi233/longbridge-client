#!/bin/bash
# 启动 lb-ui。凭证来源由 lb-ui 自己选择，本脚本只负责「编译 + 运行」。
#
# 用法：
#   ./start_lb_ui.sh          # 增量编译后运行（改完代码直接跑这个）
#   ./start_lb_ui.sh --no-build  # 跳过编译，直接跑现有二进制
set -euo pipefail

script_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "$script_dir"

if [ "${1:-}" != "--no-build" ]; then
    echo "==> 编译 lb-ui"
    cargo build -p lb-ui
fi

exec "$script_dir/target/debug/lb-ui"

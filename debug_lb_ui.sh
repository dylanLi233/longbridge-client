#!/bin/bash
# lb-ui 诊断启动：走本地mitm(8888)抓全部API请求+留存stderr日志
pkill -x lb-ui 2>/dev/null; sleep 1
export HTTPS_PROXY=http://127.0.0.1:8888
export HTTP_PROXY=http://127.0.0.1:8888
LOG=/tmp/lb-ui-debug-$(date +%H%M%S).log
echo "启动 lb-ui（诊断模式），日志: $LOG"
/Volumes/outside/orbstack/长桥/lb-app/target/debug/lb-ui 2>&1 | tee "$LOG"

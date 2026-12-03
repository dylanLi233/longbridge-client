#!/bin/bash
# 一次性把官方客户端的登录态导入到 lb-ui 自己的凭证文件，然后验证可用性。
#
# 设计意图：官方客户端只在这一个时刻被用到（导出 token），之后 lb-ui 靠
# refresh_token 自动续期并写回 ~/.lb-ui-credentials.json，不再回头读官方库。
#
# 注意：长桥是单会话 —— 只要官方客户端再启动一次，它会轮换 token，
# 我们手上这份就作废，届时需要重跑本脚本。
set -euo pipefail

script_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cred="$HOME/.lb-ui-credentials.json"
official_dir="$HOME/Library/Application Support/Longbridge"

# 官方客户端的库会拆成多个文件（凭证在带 accounts:prod 的库里，用户数据在
# 按 uuid 命名的分库里，mtime 不可信）。扫全部 db*.sqlite3，让 python 端
# 按 last_login_at 择最新。
official_dbs=("$official_dir"/db*.sqlite3)
if [ ! -e "${official_dbs[0]}" ]; then
    echo "找不到官方客户端数据库（$official_dir/db*.sqlite3）" >&2
    echo "官方客户端至少需要登录过一次，才能导出一份初始 token。" >&2
    exit 1
fi
echo "    扫描官方库：$(printf '%s ' "${official_dbs[@]}" | xargs -n1 basename | tr '\n' ' ')"

echo "==> 从官方库导出最新凭证"
python3 - "$cred" "${official_dbs[@]}" <<'PY'
import json, os, sqlite3, sys, base64, time

cred_path = sys.argv[1]
db_paths = sys.argv[2:]

def unwrap(raw):
    text = (raw or "").strip()
    if text.startswith("{"):
        try:
            value = json.loads(text)
            for key in ("token", "refresh_token", "value"):
                if isinstance(value.get(key), str):
                    return value[key]
        except Exception:
            pass
    return text.strip('"')

# 官方新版把凭证挪进 accounts:prod JSON（accounts[i]，带 last_login_at）；
# 旧版是独立的 token / refresh_token 键。全部库都扫一遍，取登录时间最新的。
candidates = []
for db_path in db_paths:
    try:
        conn = sqlite3.connect(f"file:{db_path}?mode=ro", uri=True)
        kv = dict(conn.execute("SELECT name, value FROM kvstore").fetchall())
    except Exception as error:
        print(f"    跳过 {db_path}：{error}")
        continue
    account_raw = kv.get("accounts:prod")
    if account_raw:
        try:
            data = json.loads(account_raw)
            for account in data.get("accounts", []):
                token = account.get("token")
                refresh = account.get("refresh_token")
                if token and refresh:
                    candidates.append((account.get("last_login_at") or 0, token, refresh,
                                       account.get("nickname") or ""))
        except Exception:
            pass
    legacy_token = unwrap(kv.get("token"))
    legacy_refresh = unwrap(kv.get("refresh_token"))
    if legacy_token and legacy_refresh:
        candidates.append((0, legacy_token, legacy_refresh, ""))

if not candidates:
    sys.exit("官方库里没有可用的 token / refresh_token")

candidates.sort(key=lambda item: item[0], reverse=True)
last_login, token, refresh, nickname = candidates[0]

def claims(jwt):
    part = jwt.split(".")[1]
    part += "=" * (-len(part) % 4)
    return json.loads(base64.urlsafe_b64decode(part))

previous = {}
if os.path.exists(cred_path):
    try:
        previous = json.load(open(cred_path))
    except Exception:
        previous = {}

payload = {
    "token": token,
    "refresh_token": refresh,
    "account_token": previous.get("account_token"),
    "nickname": nickname or previous.get("nickname") or "",
}
json.dump(payload, open(cred_path, "w"), ensure_ascii=False)
os.chmod(cred_path, 0o600)

fmt = lambda ts: time.strftime("%Y-%m-%d %H:%M", time.localtime(ts))
print(f"    session 有效期至 {fmt(claims(token)['exp'])}")
print(f"    refresh 有效期至 {fmt(claims(refresh)['exp'])}")
if last_login:
    print(f"    官方最近登录：{fmt(last_login)}")
print(f"    已写入 {cred_path}（权限 600）")
PY

echo "==> 验证凭证能否打通真实接口"
cd "$script_dir"
cargo run --quiet --example verify_refresh -p lb-client

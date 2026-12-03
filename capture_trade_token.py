#!/usr/bin/env python3
"""从 mitm 日志里抓最新的 trade token（x-authorization + trade refresh_token），写进 lb-ui 凭证。

用法：
  python3 capture_trade_token.py            # 抓最新的，写进 ~/.lb-ui-credentials.json
  python3 capture_trade_token.py --dry-run  # 只看不写

前提：官方客户端登过一次、切到「模拟炒股」（触发 /member/trade/auth），mitm 在 8888 抓着。
"""
import base64
import json
import os
import sys
import time

LOG = "/tmp/lb-mitm/live_lb.txt"
CRED = os.environ.get("LB_CREDENTIALS_FILE", os.path.expanduser("~/.lb-ui-credentials.json"))


def jwt_payload(token: str) -> dict:
    p = token.split(".")[1]
    p += "=" * (-len(p) % 4)
    return json.loads(base64.urlsafe_b64decode(p))


def main() -> int:
    dry = "--dry-run" in sys.argv
    latest = None  # (exp, xauth, refresh, member_id)
    for line in open(LOG):
        try:
            r = json.loads(line)
        except Exception:
            continue
        if not r.get("resp") or "trade/auth" not in r["path"]:
            continue
        body = r.get("body", "")
        if not body.rstrip().endswith("}"):
            continue  # 被 6000B 截断的旧样本
        try:
            tok = json.loads(body)["data"]["token"]
        except Exception:
            continue
        xauth, refresh = tok.get("token"), tok.get("refresh_token")
        if not xauth or not refresh:
            continue
        d = jwt_payload(xauth)
        # 只认模拟盘通道，取 exp 最新的
        if d.get("account_channel") == "lb_papertrading" and (latest is None or d["exp"] > latest[0]):
            latest = (d["exp"], xauth, refresh, d.get("member_id"))

    if not latest:
        print("没抓到 trade/auth 响应（需要官方客户端切一次「模拟炒股」）")
        return 1
    exp, xauth, refresh, member_id = latest
    rd = jwt_payload(refresh)
    print(f"member_id   : {member_id}")
    print(f"x-auth      : 过期 {time.strftime('%m-%d %H:%M:%S', time.localtime(exp))}")
    print(f"refresh     : 过期 {time.strftime('%m-%d %H:%M:%S', time.localtime(rd['exp']))}")
    if time.time() > rd["exp"]:
        print("✗ refresh_token 已过期，重新抓")
        return 1

    if dry:
        print("(dry-run，不写)")
        return 0

    cred = json.load(open(CRED))
    cred["trade_token"] = xauth
    cred["trade_refresh_token"] = refresh
    # account_token 是 lb-client 现有的字段名（持仓/选股器白名单接口用它）
    cred["account_token"] = xauth
    tmp = CRED + ".tmp"
    json.dump(cred, open(tmp, "w"), ensure_ascii=False, indent=1)
    os.replace(tmp, CRED)
    print(f"✓ 已写入 {CRED}（account_token / trade_token / trade_refresh_token）")
    return 0


if __name__ == "__main__":
    sys.exit(main())

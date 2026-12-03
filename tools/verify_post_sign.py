#!/usr/bin/env python3
"""验证长桥 POST 签名算法（2026-12-01 从 ENGINE_LOG=trace 的 `string to sign:` 逆出来的）。

签名 message：
  {method}|{path}|{ts}|token={jwt}|{base64(flatten(body))}
flatten(body)：
  - 顶层 key 按字母序
  - 数组 → key[0]=v&key[1]=v…（空数组省略）
  - 嵌套对象 → key.sub=v
  - 值原样，不 URL 编码
"""
import base64
import hashlib
import hmac
import json
import sys

SIGN_KEY = b'29fe09323c36095976771c2581d64f9895070c3f272858b48ab59f58a23fe284'
LOG = '/Users/ebupt/Library/Logs/Longbridge/gpui.2026-12-01.log'
MITM = '/tmp/lb-mitm/live_lb.txt'


def sign(msg: str) -> str:
    return base64.b64encode(hmac.new(SIGN_KEY, msg.encode(), hashlib.sha256).digest()).decode()


def scalar(v) -> str:
    if isinstance(v, bool):
        return 'true' if v else 'false'
    if v is None:
        return ''
    return str(v)


def flatten_pair(k: str, v) -> list[str]:
    if isinstance(v, list):
        if not v:
            return []
        out = []
        for i, x in enumerate(v):
            # 数组下标用 [i]；数组里的对象再用 [subkey]（官方 `securities[0][counter_id]`）
            if isinstance(x, dict):
                for kk in sorted(x.keys()):
                    out.extend(flatten_pair(f'{k}[{i}][{kk}]', x[kk]))
            else:
                out.extend(flatten_pair(f'{k}[{i}]', x))
        return out
    if isinstance(v, dict):
        if not v:
            return []
        out = []
        for kk in sorted(v.keys()):
            out.extend(flatten_pair(f'{k}.{kk}' if k else kk, v[kk]))
        return out
    return [f'{k}={scalar(v)}']


def flatten(body: dict) -> str:
    """展平后**所有 k=v 片段按 key 字符串序排**（官方 keys[0],keys[10],keys[11]…keys[1]）"""
    parts = []
    for k in body.keys():
        parts.extend(flatten_pair(k, body[k]))
    parts.sort(key=lambda kv: kv.split('=', 1)[0])
    return '&'.join(parts)


def b64(s: str) -> str:
    return base64.b64encode(s.encode()).decode()


def unb64(s: str) -> str:
    return base64.b64decode(s + '=' * (-len(s) % 4)).decode('utf-8', 'replace')


def main() -> int:
    mitm = {}
    for line in open(MITM):
        try:
            r = json.loads(line)
        except Exception:
            continue
        if r.get('resp') or r.get('ws'):
            continue
        h = r['headers']
        if 'x-timestamp' not in h or 'x-api-signature' not in h:
            continue
        mitm[h['x-timestamp']] = (h['x-api-signature'], r.get('body', ''), r['path'])

    ok = bad = 0
    shown = 0
    for l in open(LOG, encoding='utf-8', errors='replace'):
        if 'string to sign:' not in l:
            continue
        parts = l.split('string to sign: ', 1)[1].strip().split('|')
        if len(parts) < 5:
            continue
        method, path, ts, tok, p5 = parts[0], parts[1], parts[2], parts[3], '|'.join(parts[4:])
        if ts not in mitm:
            continue
        sig, body, _ = mitm[ts]
        try:
            body_json = json.loads(body)
        except Exception:
            continue
        my_flat = flatten(body_json)
        msg = f'{method}|{path}|{ts}|{tok}|{b64(my_flat)}'
        if sign(msg) == sig:
            ok += 1
        else:
            bad += 1
            if shown < 3:
                shown += 1
                print(f'✗ {path} ts={ts}')
                print(f'   官方 p5: {unb64(p5)[:220]}')
                print(f'   我的 flat: {my_flat[:220]}')
    print(f'\nPOST 签名验证: ✓ {ok} 条匹配, ✗ {bad} 条不匹配')
    return 0 if bad == 0 and ok > 0 else 1


if __name__ == '__main__':
    sys.exit(main())

"""Owned synthetic preview observations only. No device or network imports."""
import json

TTL_MS = 15000
BODY = "Android UI preview"
DENIED = "文件授权或版本已变化，终端仍可用"


def classify(rows, expired, *, crossed=False):
    texts = {row.get("text", "") for row in rows}
    if BODY in texts and "完成" in texts:
        return False
    if ((expired or crossed) and DENIED in texts and "完成" not in texts and BODY not in texts
            and any(row.get("content-desc") == "终端" for row in rows)):
        # A straddling dump may legitimately contain the first denial. It
        # cannot establish when clearance occurred; require another fresh dump.
        return expired
    raise RuntimeError("open preview continuity or file-only expiry unconfirmed")


def grant_deadline(raw, actor, source):
    record = json.loads(raw)
    entries = [entry for entry in record["publications"]
               if entry["kind"] == "file" and entry["id"] == "document"]
    if len(entries) != 1 or entries[0]["source"] != str(source.resolve()):
        raise RuntimeError("owned file publication mismatch")
    grants = [grant for grant in entries[0]["grants"] if grant["subject"] == actor]
    if (len(grants) != 1 or any(type(grants[0].get(key)) is not int
                              for key in ("issued_ms", "until_ms"))
            or grants[0]["until_ms"] - grants[0]["issued_ms"] != TTL_MS):
        raise RuntimeError("unique measured file grant mismatch")
    return grants[0]["until_ms"]

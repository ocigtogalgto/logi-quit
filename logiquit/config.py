"""Settings saved between runs (in %APPDATA%\\LogiQuit\\config.json on Windows)."""
from __future__ import annotations

import json
import os
from pathlib import Path

DEFAULTS = {
    "dpi_stages": [400, 800, 1600, 3200, 6400],
    "active_stage": 1,
    "rate": 1000,
    "software_mode": False,   # False = leave the mouse on its onboard memory
    "reapply_on_reconnect": True,
}


def config_path() -> Path:
    base = os.environ.get("APPDATA") or os.path.join(Path.home(), ".config")
    return Path(base) / "LogiQuit" / "config.json"


def load() -> dict:
    cfg = dict(DEFAULTS)
    try:
        cfg.update(json.loads(config_path().read_text("utf-8")))
    except (OSError, ValueError):
        pass
    stages = [int(x) for x in cfg.get("dpi_stages") or DEFAULTS["dpi_stages"]][:5]
    cfg["dpi_stages"] = stages
    cfg["active_stage"] = max(0, min(len(stages) - 1, int(cfg["active_stage"])))
    return cfg


def save(cfg: dict):
    p = config_path()
    p.parent.mkdir(parents=True, exist_ok=True)
    tmp = p.with_suffix(".tmp")
    tmp.write_text(json.dumps(cfg, indent=2), "utf-8")
    tmp.replace(p)

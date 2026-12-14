"""READ-ONLY dump of onboard profile memory. Writes onboard-dump.txt and
onboard-backup.bin (raw sectors) next to the app. Changes nothing on the mouse."""
import json
import time
from pathlib import Path

from .device import Mouse
from .onboard import BUTTONS_OFFSET, Onboard, crc_ok

ROOT = Path(__file__).resolve().parent.parent


def main():
    out = [f"onboard dump {time.strftime('%Y-%m-%d %H:%M:%S')}"]
    m = Mouse.open()
    out.append(f"device: {m.name()}  fw: {m.firmware()}")
    ob = Onboard(m.h)
    out.append(f"info: {ob.raw_info.hex()}  memory={ob.memory} format={ob.profile_format} "
               f"profiles={ob.profile_count} buttons={ob.button_count} "
               f"sectors={ob.sector_count} size={ob.sector_size}")
    out.append(f"mode: {m.get_mode()}  active profile: {m.h.call(0x8100, 4)[:2].hex()}")
    backup = {}
    try:
        dsec, entries = ob.directory()
        out.append(f"directory sector 0x{dsec:04X}: {[(hex(s), e) for s, e in entries]}")
    except Exception as e:
        out.append(f"directory: ERROR {e}")
        entries = []
    sectors = sorted({0x0000, 0x0100} | {s for s, _ in entries} |
                     set(range(1, ob.profile_count + 1)) |
                     set(range(0x0101, 0x0101 + ob.profile_count)))
    for s in sectors:
        try:
            data = ob.read_sector(s)
        except Exception as e:
            out.append(f"\nsector 0x{s:04X}: ERROR {e}")
            continue
        backup[f"{s:04X}"] = data.hex()
        empty = all(b == 0xFF for b in data) or all(b == 0 for b in data)
        out.append(f"\nsector 0x{s:04X}: crc_ok={crc_ok(data)} empty={empty}")
        for off in range(0, len(data), 16):
            out.append(f"  {off:3d}: {data[off:off + 16].hex(' ')}")
        if not empty and s not in (0x0000, 0x0100):
            dpis = [int.from_bytes(data[3 + 2 * i:5 + 2 * i], "little") for i in range(5)]
            btns = [data[BUTTONS_OFFSET + 4 * i:BUTTONS_OFFSET + 4 * i + 4].hex()
                    for i in range(ob.button_count)]
            out.append(f"  parsed: rate_byte={data[0]} dpi_idx={data[1]} dpis={dpis}")
            out.append(f"  buttons: {btns}")
    m.close()
    (ROOT / "onboard-dump.txt").write_text("\n".join(out) + "\n", "utf-8")
    (ROOT / "onboard-backup.json").write_text(json.dumps(backup, indent=1), "utf-8")


if __name__ == "__main__":
    main()

"""Verify real native smoke report without accepting software FPS as hardware."""
import json
import math
import struct
import sys
from pathlib import Path

root = Path(sys.argv[1])
report = json.loads((root / "report.json").read_text(encoding="utf8"))
assert report["status"] == "complete", report
assert report["scenes"], report
assert report["hardware_target"]["status"] == "not_assessed"
for scene in report["scenes"]:
    side = scene["fixture_metres"]
    assert side in (30, 100)
    assert scene["status"] == "complete", scene
    assert scene["adapter"]["classification"] == "software", scene["adapter"]
    assert scene["render"]["actual_resolution"] == [1920, 1080]
    assert scene["render"]["settings"]["preset"] == "Medium"
    assert scene["fixture"]["plants"] == {30: 334, 100: 1120}[side]
    assert scene["fixture"]["ground_cover_fields"] == 2
    assert not scene["pipeline_errors"], scene["pipeline_errors"]
    assert scene["pipeline_retry_pending"] == scene["pipeline_pending"] == 0
    assert scene["pipeline_retry_frames"] >= 0
    assert scene["protocol"]["smoke"]
    phases = scene["phases"]
    assert len(phases) == (1 if scene["protocol"]["static_only"] else 2)
    folder = root / f"scene-{side}"
    fixture = (folder / "fixture.json").read_bytes()
    hash64 = 0xcbf29ce484222325
    for byte in fixture:
        hash64 = ((hash64 ^ byte) * 0x100000001b3) & ((1 << 64) - 1)
    assert f"{hash64:016x}" == scene["fixture"]["fnv1a64"]
    for phase in phases:
        metric = phase["completed_frame_intervals"]
        n = scene["protocol"]["sample_frames_per_phase"]
        assert metric["samples"] == n
        assert phase["target"]["status"] == "not_assessed"
        for key in ("min_ms", "p50_ms", "p95_ms", "p99_ms", "max_ms", "mean_ms"):
            assert math.isfinite(metric[key]) and metric[key] > 0
        assert metric["min_ms"] <= metric["p50_ms"] <= metric["p95_ms"] <= metric["p99_ms"] <= metric["max_ms"]
        assert len(phase["samples_raw_ms"]["completed"]) == n
        png = (folder / f'warmup-{phase["phase"]}.png').read_bytes()
        assert png[:8] == b"\x89PNG\r\n\x1a\n"
        assert struct.unpack(">II", png[16:24]) == (1920, 1080)
        gpu = phase["gpu_main_opaque_pass_timestamp"]
        if gpu is not None:
            assert gpu["samples"] >= 3 and 0 < gpu["p95_ms"] < math.inf
print("Actual software-adapter GPU diagnostic smoke verified; hardware target NOT ASSESSED.")

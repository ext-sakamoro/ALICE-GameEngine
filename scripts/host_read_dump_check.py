#!/usr/bin/env python3
"""Reads a VK_LAYER_LUNARG_api_dump text log and checks every image readback.

A readback is a vkCmdCopyImageToBuffer into a buffer, in a command buffer that is then
submitted. It is covered when, later in the same submission (command buffers in submit
order), a vkCmdPipelineBarrier / vkCmdPipelineBarrier2 has a HOST destination stage and a
HOST_READ destination access over that buffer (buffer barrier on it, or a global memory
barrier). Vulkan spec 7.9: device writes reach the host only through such a dependency.

Prints one line: DUMPCHECK|<name>|readbacks=N|covered=N|waited=N|map_after=N|maps=N|verdict
verdict: NOTRUN when readbacks == 0 (nothing compared); PASS when covered == waited == readbacks;
FAIL otherwise (copies happened, a barrier or a wait is missing). Exit 0 / 1 / 2 for PASS / FAIL / NOTRUN.
"""
import re
import sys

HEAD = re.compile(r"^(vk\w+)\(.*\) returns ")
# `name: type = value`, where the value may be followed by a debug label in brackets
# (`0x51 [scene image readback]`) and/or flag names in parentheses (`8192 (VK_ACCESS_HOST_READ_BIT)`),
# and a struct header ends with `:`.
FIELD = re.compile(
    r"^(\s*)([A-Za-z_][\w]*(?:\[\d+\])?):\s+(.*?)\s*=\s*(\S+?):?(?:\s+\[[^\]]*\])?(?:\s+\((.*)\))?:?\s*$"
)


def calls(path):
    name, lines = None, []
    with open(path, errors="replace") as f:
        for raw in f:
            line = raw.rstrip("\n")
            m = HEAD.match(line)
            if m:
                if name:
                    yield name, lines
                name, lines = m.group(1), []
            elif name and line.strip():
                if line.startswith("Thread "):
                    yield name, lines
                    name, lines = None, []
                else:
                    lines.append(line)
    if name:
        yield name, lines


def fields(lines):
    out = []
    for line in lines:
        m = FIELD.match(line)
        if m:
            out.append((len(m.group(1)), m.group(2), m.group(3), m.group(4), m.group(5) or ""))
    return out


def first(fs, key):
    for _, k, _, v, flags in fs:
        if k == key:
            return v, flags
    return None, ""


def elements(fs, prefix):
    """Groups the fields under each `prefix[i]` header by indentation."""
    res, cur, ind = [], None, None
    for depth, k, typ, v, flags in fs:
        if re.fullmatch(re.escape(prefix) + r"\[\d+\]", k):
            cur, ind = {}, depth
            res.append(cur)
            continue
        if cur is not None:
            if depth <= ind:
                cur = None
                continue
            cur.setdefault(k, (v, flags))
    return res


def main():
    path, label = sys.argv[1], sys.argv[2]
    recorded = {}  # cmdbuf -> list of events in record order
    pending = []   # submitted readbacks waiting for a wait call: dicts
    readbacks = covered = waited = map_after = maps = 0
    for name, lines in calls(path):
        fs = fields(lines)
        if name == "vkBeginCommandBuffer":
            cb, _ = first(fs, "commandBuffer")
            recorded[cb] = []
        elif name == "vkCmdCopyImageToBuffer":
            cb, _ = first(fs, "commandBuffer")
            buf, _ = first(fs, "dstBuffer")
            recorded.setdefault(cb, []).append(("copy", buf))
        elif name in ("vkCmdPipelineBarrier", "vkCmdPipelineBarrier2", "vkCmdPipelineBarrier2KHR"):
            cb, _ = first(fs, "commandBuffer")
            if name == "vkCmdPipelineBarrier":
                _, stage = first(fs, "dstStageMask")
                host_stage = "HOST_BIT" in stage
                bufs = [(e.get("dstAccessMask", ("", ""))[1], e.get("buffer", ("", ""))[0], host_stage)
                        for e in elements(fs, "pBufferMemoryBarriers")]
                glob = [(e.get("dstAccessMask", ("", ""))[1], host_stage)
                        for e in elements(fs, "pMemoryBarriers")]
            else:
                bufs = [(e.get("dstAccessMask", ("", ""))[1], e.get("buffer", ("", ""))[0],
                         "HOST_BIT" in e.get("dstStageMask", ("", ""))[1])
                        for e in elements(fs, "pBufferMemoryBarriers")]
                glob = [(e.get("dstAccessMask", ("", ""))[1],
                         "HOST_BIT" in e.get("dstStageMask", ("", ""))[1])
                        for e in elements(fs, "pMemoryBarriers")]
            hit = {b for acc, b, hs in bufs if hs and "HOST_READ_BIT" in acc}
            everything = any(hs and "HOST_READ_BIT" in acc for acc, hs in glob)
            recorded.setdefault(cb, []).append(("barrier", hit, everything))
        elif name in ("vkQueueSubmit", "vkQueueSubmit2", "vkQueueSubmit2KHR"):
            cbs = [v for _, k, typ, v, _ in fs
                   if "VkCommandBuffer" in typ and "*" not in typ and k != "pCommandBuffers"]
            last_copy, order = {}, []
            for cb in cbs:
                order.extend(recorded.get(cb, []))
            for i, ev in enumerate(order):
                if ev[0] == "copy":
                    last_copy[ev[1]] = i
            for buf, i in last_copy.items():
                readbacks += 1
                ok = any(ev[0] == "barrier" and (buf in ev[1] or ev[2]) for ev in order[i + 1:])
                covered += ok
                pending.append({"buf": buf, "waited": False})
        elif name in ("vkWaitForFences", "vkWaitSemaphores", "vkWaitSemaphoresKHR", "vkQueueWaitIdle",
                      "vkDeviceWaitIdle"):
            for p in pending:
                if not p["waited"]:
                    p["waited"] = True
                    waited += 1
        elif name == "vkMapMemory" or name == "vkMapMemory2KHR" or name == "vkMapMemory2":
            maps += 1
            if any(p["waited"] for p in pending):
                map_after += 1
    # NOTRUN: no readback reached a submit, so nothing was compared (never a killed mutant)
    if readbacks == 0:
        verdict = "NOTRUN"
    elif covered == readbacks and waited == readbacks:
        verdict = "PASS"
    else:
        verdict = "FAIL"
    print(f"DUMPCHECK|{label}|readbacks={readbacks}|covered={covered}|waited={waited}"
          f"|map_after={map_after}|maps={maps}|{verdict}|")
    return {"PASS": 0, "FAIL": 1, "NOTRUN": 2}[verdict]


if __name__ == "__main__":
    sys.exit(main())

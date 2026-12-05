"""Import or retarget in-place clips for the bundled UAL avatars."""

import copy
import json
import math
from pathlib import Path
import struct


MODEL_DIR = Path(__file__).resolve().parents[2] / "models" / "character" / "UAL"
# Both UAL1 crouch clips fit in this authored mesh envelope before normalization.
# Root-local +Z is scene +Y. A normalized clip scales to the active crouch height at runtime.
CROUCH_SOURCE_ENVELOPE = 1.2


def load_glb(path):
    data = path.read_bytes()
    assert struct.unpack_from("<4sII", data) == (b"glTF", 2, len(data))
    json_size, json_type = struct.unpack_from("<I4s", data, 12)
    bin_offset = 20 + json_size
    bin_size, bin_type = struct.unpack_from("<I4s", data, bin_offset)
    assert json_type == b"JSON" and bin_type == b"BIN\0"
    assert bin_offset + 8 + bin_size == len(data)
    doc = json.loads(data[20:bin_offset])
    assert len(doc["buffers"]) == 1 and "uri" not in doc["buffers"][0]
    return doc, bytearray(data[bin_offset + 8 : bin_offset + 8 + doc["buffers"][0]["byteLength"]])


def encode_glb(doc, data):
    doc["buffers"][0]["byteLength"] = len(data)
    text = json.dumps(doc, separators=(",", ":"), ensure_ascii=False).encode()
    text += b" " * (-len(text) % 4)
    data.extend(b"\0" * (-len(data) % 4))
    return (
        struct.pack("<4sIII4s", b"glTF", 2, 28 + len(text) + len(data), len(text), b"JSON")
        + text + struct.pack("<I4s", len(data), b"BIN\0") + data
    )


def joint_paths(doc):
    nodes = doc["nodes"]
    parents = {child: i for i, node in enumerate(nodes) for child in node.get("children", [])}

    def path(index):
        name = nodes[index]["name"]
        return path(parents[index]) + (name,) if index in parents else (name,)

    joints = {i for skin in doc["skins"] for i in skin["joints"]}
    paths = {i: path(i) for i in joints}
    assert len(set(paths.values())) == len(paths)
    return paths


def read_samples(doc, data, index):
    accessor = doc["accessors"][index]
    view = doc["bufferViews"][accessor["bufferView"]]
    assert accessor["componentType"] == 5126 and "sparse" not in accessor
    assert view["buffer"] == 0 and "extensions" not in view
    width = {"SCALAR": 1, "VEC3": 3, "VEC4": 4}[accessor["type"]]
    fmt = struct.Struct("<" + "f" * width)
    offset = view.get("byteOffset", 0) + accessor.get("byteOffset", 0)
    stride = view.get("byteStride", fmt.size)
    return accessor, [fmt.unpack_from(data, offset + i * stride) for i in range(accessor["count"])], fmt


def multiply_quaternions(a, b):
    x, y, z, w = a
    i, j, k, l = b
    return (w*i + x*l + y*k - z*j, w*j + y*l + z*i - x*k,
            w*k + z*l + x*j - y*i, w*l - x*i - y*j - z*k)


def retarget(samples, source, target, prop):
    default = {"translation": (0, 0, 0), "rotation": (0, 0, 0, 1), "scale": (1, 1, 1)}[prop]
    src, dst = source.get(prop, default), target.get(prop, default)
    if tuple(src) == tuple(dst):
        return samples
    # Match the relative-rest mapping used by the existing female Idle/Jump/Walk clips.
    if prop == "translation":
        return [tuple(b + x - a for x, a, b in zip(p, src, dst)) for p in samples]
    if prop == "scale":
        return [tuple(b * x / a for x, a, b in zip(p, src, dst)) for p in samples]
    x, y, z, w = src
    offset = multiply_quaternions(dst, (-x, -y, -z, w))
    poses = [multiply_quaternions(offset, q) for q in samples]
    return [tuple(x / math.hypot(*q) for x in q) for q in poses]


def import_clip(source, source_data, doc, data, name, output_name):
    source_paths = joint_paths(source)
    target_joints = {path: i for i, path in joint_paths(doc).items()}
    assert set(source_paths.values()) == set(target_joints)
    clip = copy.deepcopy(next(clip for clip in source["animations"] if clip["name"] == name))
    clip["name"] = output_name
    times = {}

    def append_accessor(index, transform=lambda samples: samples):
        accessor, samples, fmt = read_samples(source, source_data, index)
        data.extend(b"\0" * (-len(data) % 4))
        offset = len(data)
        for sample in transform(samples):
            data.extend(fmt.pack(*sample))
        view = len(doc["bufferViews"])
        doc["bufferViews"].append({"buffer": 0, "byteOffset": offset, "byteLength": len(data) - offset})
        entry = {k: v for k, v in accessor.items() if k not in {"bufferView", "byteOffset", "min", "max"}}
        entry["bufferView"] = view
        if "min" in accessor or "max" in accessor:
            columns = list(zip(*fmt.iter_unpack(data[offset:])))
            entry["min"] = [min(column) for column in columns]
            entry["max"] = [max(column) for column in columns]
        doc["accessors"].append(entry)
        return len(doc["accessors"]) - 1

    samplers = []
    for channel in clip["channels"]:
        target = channel["target"]
        src = target["node"]
        dst = target_joints[source_paths[src]]
        sampler = clip["samplers"][channel["sampler"]].copy()
        assert sampler.get("interpolation", "LINEAR") == "LINEAR"
        time = sampler["input"]
        if time not in times:
            times[time] = append_accessor(time)
        sampler["input"] = times[time]
        def map_samples(samples):
            prop = target["path"]
            samples = retarget(samples, source["nodes"][src], doc["nodes"][dst], prop)
            if output_name != name and source_paths[src][-1] == "root":
                if prop == "scale":
                    return [(x, y, z / CROUCH_SOURCE_ENVELOPE) for x, y, z in samples]
                if prop == "translation":
                    assert all(not any(value) for value in samples), "crouch clips must be in place"
                if prop == "rotation":
                    q = math.sqrt(0.5)
                    assert all(max(abs(x + q), abs(y), abs(z), abs(w - q)) < 1e-6 for x, y, z, w in samples)
            return samples

        sampler["output"] = append_accessor(sampler["output"], map_samples)
        target["node"] = dst
        channel["sampler"] = len(samplers)
        samplers.append(sampler)
    clip["samplers"] = samplers
    doc["animations"].append(clip)


def import_from(source_name, target_names, clips):
    source, source_data = load_glb(MODEL_DIR / source_name)
    for target_name in target_names:
        path = MODEL_DIR / target_name
        doc, data = load_glb(path)
        existing = {clip["name"] for clip in doc["animations"]}
        missing = [(name, output_name) for name, output_name in clips if output_name not in existing]
        if not missing:
            continue
        for name, output_name in missing:
            import_clip(source, source_data, doc, data, name, output_name)
        path.write_bytes(encode_glb(doc, data))


def main():
    male, female = "UAL1_Standard.glb", "Mannequin_F_UAL1.glb"
    import_from("UAL2_Standard.glb", (male, female), (("Shield_Dash", "Shield_Dash"),))
    import_from(male, (male, female), (
        ("Crouch_Idle_Loop", "Crouch_Idle_Normalized"),
        ("Crouch_Fwd_Loop", "Crouch_Fwd_Normalized"),
    ))


if __name__ == "__main__":
    main()

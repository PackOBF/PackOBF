"""Minecraft releases and resource formats supported by the test tools."""

from dataclasses import dataclass


@dataclass(frozen=True)
class McVersionSpec:
    mc_version: str
    pack_format: int
    packobf_target: str
    minor: int = 0
    aliases: tuple[str, ...] = ()


VERSIONS: dict[str, McVersionSpec] = {
    "1.21.1": McVersionSpec("1.21.1", 34, "v1-21-1"),
    "1.21.3": McVersionSpec("1.21.3", 42, "v1-21-2", aliases=("1.21.2",)),
    "1.21.4": McVersionSpec("1.21.4", 46, "v1-21-4"),
    "1.21.5": McVersionSpec("1.21.5", 55, "v1-21-5"),
    "1.21.6": McVersionSpec("1.21.6", 63, "v1-21-6"),
    "1.21.8": McVersionSpec("1.21.8", 64, "v1-21-7", aliases=("1.21.7",)),
    "1.21.10": McVersionSpec("1.21.10", 69, "v1-21-9", aliases=("1.21.9",)),
    "1.21.11": McVersionSpec("1.21.11", 75, "v1-21-11"),
    "26.1": McVersionSpec("26.1", 84, "v26-1", aliases=("26.1.1", "26.1.2")),
    "26.2": McVersionSpec("26.2", 88, "v26-2"),
    "26.3": McVersionSpec("26.3", 97, "v26-3", minor=1),
    "26.4.1": McVersionSpec("26.4.1", 104, "v26-4", aliases=("26.4",)),
}

FORMAT_TO_VERSION: dict[int, McVersionSpec] = {v.pack_format: v for v in VERSIONS.values()}

MC_TO_TARGET = {
    name: spec.packobf_target
    for spec in VERSIONS.values()
    for name in (spec.mc_version, *spec.aliases)
}


def versions_in_range(min_format: int, max_format: int) -> list[str]:
    """One representative client per supported format, in release order."""
    return [v.mc_version for v in VERSIONS.values() if min_format <= v.pack_format <= max_format]

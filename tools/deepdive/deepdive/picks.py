"""Keep-picks guard for anything that rewrites an episode's images.json from a plan."""


def carry_picks(old_entries, new_entries):
    """new_entries plus every old entry that is picked (or placed from the picture library) and that the plan no longer names,
    unchanged, so a re-plan never retires a chosen picture. Returns (entries, the ids carried over)."""
    planned = {e["id"] for e in new_entries}
    kept = [o for o in old_entries if o["id"] not in planned and (o.get("status") == "picked" or o.get("from_library"))]
    return list(new_entries) + kept, [o["id"] for o in kept]

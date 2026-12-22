import struct
import sys

EVENT_ROUTE_RULE_FMT = "<IHHQ"
EVENT_ROUTE_RULE_SIZE = 16

EVENT_MATCH_ANY = 0
EVENT_MATCH_FIELD_U32 = 1
EVENT_MATCH_FIELD_U64 = 2
EVENT_MATCH_BLOCK_TAG_AT_U32 = 3
EVENT_MATCH_ENTITY_HAS_COMPONENT_AT_U64 = 4
INVALID_BLOCK_ID = 0xFFFFFFFF


def fnv1a_64_hash(data: bytes) -> int:
    value = 0xCBF29CE484222325
    for byte in data:
        value ^= byte
        value = (value * 0x00000100000001B3) & 0xFFFFFFFFFFFFFFFF
    return value


class SimEventRouter:
    def __init__(self, block_tags: dict[int, list[int]]):
        self.block_tags = block_tags
        self.wildcards: dict[int, list[int]] = {}
        self.u32_dense: dict[tuple[int, int], dict[int, list[int]]] = {}
        self.entries_count = 0

    def register(self, rules: list[tuple[int, int, int, int]]) -> int:
        route_id = self.entries_count
        self.entries_count += 1
        for msg_handle, match_kind, field_offset, match_value in rules:
            if match_kind == EVENT_MATCH_ANY:
                self.wildcards.setdefault(msg_handle, []).append(route_id)
            elif match_kind == EVENT_MATCH_FIELD_U32:
                val = match_value & 0xFFFFFFFF
                if val == INVALID_BLOCK_ID:
                    continue
                bucket = self.u32_dense.setdefault((msg_handle, field_offset), {})
                bucket.setdefault(val, []).append(route_id)
            elif match_kind == EVENT_MATCH_BLOCK_TAG_AT_U32:
                for block_id in self.block_tags.get(match_value, []):
                    bucket = self.u32_dense.setdefault((msg_handle, field_offset), {})
                    bucket.setdefault(block_id, []).append(route_id)
        return route_id

    def route_frame(self, events: list[tuple[int, bytes]]) -> dict[int, list[int]]:
        inboxes: dict[int, list[int]] = {}
        last_seen: dict[int, int] = {}

        def push(route_id: int, record_idx: int) -> None:
            if last_seen.get(route_id) == record_idx:
                return
            last_seen[route_id] = record_idx
            inboxes.setdefault(route_id, []).append(record_idx)

        for record_idx, (msg_handle, payload) in enumerate(events):
            for route_id in self.wildcards.get(msg_handle, []):
                push(route_id, record_idx)
            for (h, offset), table in self.u32_dense.items():
                if h != msg_handle or offset + 4 > len(payload):
                    continue
                val = struct.unpack_from("<I", payload, offset)[0]
                for route_id in table.get(val, []):
                    push(route_id, record_idx)
        return inboxes


def main() -> int:
    assert struct.calcsize(EVENT_ROUTE_RULE_FMT) == EVENT_ROUTE_RULE_SIZE
    packed = struct.pack(EVENT_ROUTE_RULE_FMT, 1, EVENT_MATCH_FIELD_U32, 12, 42)
    assert len(packed) == 16

    cactus_tag = fnv1a_64_hash(b"cactus")
    assert cactus_tag != fnv1a_64_hash(b"edible_grass")

    router = SimEventRouter({cactus_tag: [10, 11]})
    cactus_route = router.register([
        (1, EVENT_MATCH_FIELD_U32, 12, 10),
        (1, EVENT_MATCH_BLOCK_TAG_AT_U32, 12, cactus_tag),
    ])
    unresolved_route = router.register([
        (1, EVENT_MATCH_FIELD_U32, 12, INVALID_BLOCK_ID),
    ])

    def block_broken(block_id: int) -> tuple[int, bytes]:
        return (1, struct.pack("<iiiIII", 0, 0, 0, block_id, 0, 0))

    assert router.route_frame([]) == {}
    assert router.route_frame([block_broken(2)]) == {}

    inboxes = router.route_frame([block_broken(2), block_broken(10), block_broken(11)])
    assert inboxes.get(cactus_route) == [1, 2]
    assert unresolved_route not in inboxes

    burst = [block_broken(10) for _ in range(50)]
    burst_inboxes = router.route_frame(burst)
    assert len(burst_inboxes[cactus_route]) == 50

    print("event_routing_sim: OK (ABI 16B, tag expansion, O(1) dedup, sentinel, burst=50)")
    return 0


if __name__ == "__main__":
    sys.exit(main())

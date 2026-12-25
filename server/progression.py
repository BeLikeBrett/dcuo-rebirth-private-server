"""Pure private-server progression policy; no database or runtime side effects.

Health/power wire fields are recovered; their growth and level skill-point
budget follows the community-documented odd-level rule (not official proof).
Pool growth is AUTHORED balance, not retail formulas. Interface24/property7 stat
records and skill-point UI fields have no proven semantic mapping here.
See docs/progression.md for evidence and the parent's transaction contract.
"""
from dataclasses import dataclass

import avatar_experience
import avatar_vitals
import kcodec

MAX_LEVEL = 30
POLICY_VERSION = 2
# Preserve current starter pools; make the level30 profile materially stronger.
BASE_HEALTH = 100
BASE_POWER = 698
HEALTH_PER_LEVEL = 100
POWER_PER_LEVEL = 100
# Community Level/Skills pages: earned at3,5,...29; no initial unspent or feats.
# This counts only level-earned grants, not the permanently allocated weapon.
LEVEL_SKILL_POINTS = tuple((level - 1) // 2 for level in range(1, MAX_LEVEL + 1))


def _integer(value, minimum, maximum, label):
    if type(value) is not int or not minimum <= value <= maximum:
        raise ValueError('invalid ' + label)
    return value


@dataclass(frozen=True)
class Profile:
    level: int
    base_health: int
    base_power: int
    level_skill_points: int
    # None means unmapped, not zero stats or zero skill points in the client.
    native_stat_table: bytes | None = None
    native_skill_point_fields: bytes | None = None
    policy_version: int = POLICY_VERSION


def profile(level):
    """Working authored pool maxima; deliberately no guessed type29 records."""
    _integer(level, 1, MAX_LEVEL, 'level')
    return Profile(level, BASE_HEALTH + (level - 1) * HEALTH_PER_LEVEL,
                   BASE_POWER + (level - 1) * POWER_PER_LEVEL,
                   LEVEL_SKILL_POINTS[level - 1])


def resize_pool(current, old_maximum, new_maximum):
    """Preserve absolute deficit on growth, clamp shrink, never revive zero.

    Reapplying the same maximum cannot refill either resource. The zero rule
    also keeps an exhausted power pool empty until normal regeneration.
    """
    _integer(old_maximum, 1, 0x7fffffffffffffff, 'old pool maximum')
    _integer(new_maximum, 1, 0x7fffffffffffffff, 'new pool maximum')
    _integer(current, 0, old_maximum, 'pool current')
    if current == 0:
        return 0
    return min(new_maximum, current + max(0, new_maximum - old_maximum))


@dataclass(frozen=True)
class LevelPlan:
    profile: Profile
    xp: int
    credited_level_points: int
    unspent_skill_points: int
    granted_skill_points: int
    new_abilities: tuple[int, ...]


def plan_level(xp, current_level, credited_level_points, unspent_skill_points,
               known=(), *, unlocked=None):
    """Plan an earned update or explicit XP boost inside the caller's transaction.

    unlocked(level) is the parent's cumulative Rage ID catalog. No content
    import, tray placement, spending, feat award or commit occurs here.
    Persist credited_level_points alongside the grant to make retries safe.
    """
    _integer(current_level, 1, MAX_LEVEL, 'current level')
    _integer(credited_level_points, 0, MAX_LEVEL - 1, 'credited level points')
    _integer(unspent_skill_points, 0, 0x7fffffff, 'unspent skill points')
    level = avatar_experience.level_for_xp(xp)
    if level < current_level:
        raise ValueError('XP below persisted level; explicit reconciliation required')
    result = profile(level)
    if credited_level_points > result.level_skill_points:
        raise ValueError('credited level points exceed profile entitlement')
    grant = result.level_skill_points - credited_level_points
    _integer(unspent_skill_points + grant, 0, 0x7fffffff, 'resulting skill points')
    known = set(known)
    eligible = set(unlocked(level)) if unlocked is not None else set()
    for identifier in known | eligible:
        _integer(identifier, 0, 0xfffffffe, 'ability identifier')
    return LevelPlan(result, xp, result.level_skill_points,
                     unspent_skill_points + grant, grant,
                     tuple(sorted(eligible - known)))


def native_components(result, current_health, current_power):
    """Same sparse proven fields for bootstrap AND post-commit MainPush.

    Merge interface24 fields with the existing property7 envelope; do not
    replace that required table with this sparse payload. No point UI fields.
    """
    if not isinstance(result, LevelPlan) or result.profile != profile(result.profile.level):
        raise ValueError('invalid progression plan')
    if avatar_experience.level_for_xp(result.xp) != result.profile.level:
        raise ValueError('inconsistent progression level and XP')
    health = avatar_vitals.health_component(current_health, result.profile.base_health)
    power = avatar_vitals.power_component(current_power, result.profile.base_power)
    return {8: bytes((health[0] + power[0],)) + health[1:] + power[1:],
            24: avatar_experience.component(result.xp),
            46: avatar_vitals.level_component(result.profile.level)}


def supercharge_component(current, maximum):
    """Sparse interface8 properties1/2: current/max SC, compact signed32.

    Consumer140ba9970 proves both through named HUD/tray callbacks, matching
    cached fields read by140e166a0's SuperchargeData branch. Maximum is supplied
    by the parent; 10000 is existing authored capacity, not a native default.
    Merge with interface8 pool fields for bootstrap; push this pair after an SC
    change. The unchanged native_components API does not implicitly add SC.
    """
    _integer(maximum, 1, 0x7fffffff, 'supercharge maximum')
    _integer(current, 0, maximum, 'supercharge current')
    return bytes((2, 1)) + kcodec.signed(current) + bytes((2,)) + kcodec.signed(maximum)


@dataclass(frozen=True)
class StatRule:
    """Trusted integration mapping, never assembled from a client request.

    evidence must identify the traced numeric stat-ID meaning. per_point and
    rank_limit are separately authored balance choices. No rules ship yet.
    """
    stat_id: int
    name: str
    per_point: int
    rank_limit: int
    evidence: str

    def validate(self):
        _integer(self.stat_id, 0, 0xffffffff, 'stat identifier')
        _integer(self.per_point, 1, 1000000, 'stat increment')
        _integer(self.rank_limit, 1, 1000000, 'stat rank limit')
        if not isinstance(self.name, str) or not self.name.strip():
            raise ValueError('missing stat name')
        if not isinstance(self.evidence, str) or not self.evidence.strip():
            raise ValueError('missing stat mapping evidence')


PROVEN_STAT_RULES = ()


@dataclass(frozen=True)
class SpendingPlan:
    unspent_skill_points: int
    allocations: tuple[tuple[int, int], ...]
    stat_bonuses: tuple[tuple[str, int], ...]


def spend_points(unspent, allocations, stat_id, points, *, rules=PROVEN_STAT_RULES):
    """Pure validated allocation; empty proven registry disables spending.

    Parent must persist allocations AND remaining points atomically. This
    computes named server bonuses, never writes a native stat table.
    """
    _integer(unspent, 0, 0x7fffffff, 'unspent skill points')
    _integer(stat_id, 0, 0xffffffff, 'stat identifier')
    _integer(points, 1, 0x7fffffff, 'spending amount')
    registry = {}
    for rule in rules:
        if not isinstance(rule, StatRule):
            raise ValueError('invalid stat rule')
        rule.validate()
        if rule.stat_id in registry or any(r.name == rule.name for r in registry.values()):
            raise ValueError('duplicate stat mapping')
        registry[rule.stat_id] = rule
    if stat_id not in registry:
        raise ValueError('stat identifier has no proven mapping')
    ranks = {}
    for identifier, rank in allocations:
        _integer(identifier, 0, 0xffffffff, 'allocated stat identifier')
        if identifier not in registry or identifier in ranks:
            raise ValueError('unknown or duplicate allocated stat')
        ranks[identifier] = _integer(rank, 0, registry[identifier].rank_limit, 'stat rank')
    if points > unspent:
        raise ValueError('insufficient skill points')
    if ranks.get(stat_id, 0) + points > registry[stat_id].rank_limit:
        raise ValueError('stat rank limit exceeded')
    ranks[stat_id] = ranks.get(stat_id, 0) + points
    bonuses = tuple(sorted((registry[i].name, rank * registry[i].per_point)
                           for i, rank in ranks.items()))
    return SpendingPlan(unspent - points, tuple(sorted(ranks.items())), bonuses)

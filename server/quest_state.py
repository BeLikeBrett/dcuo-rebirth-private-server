"""Owned quest-tracker state, shared by ship scripts and future quest content.

Interface 54's objective/waypoint codec is capture/native evidence. This module
applies that content to a local state machine; it does not infer quest triggers,
grant rewards, or treat an unknown map value as an authored objective.
"""
from copy import deepcopy
import hashlib
import math
import struct

import quest_tracker as Q


def fingerprint(payloads):
    """Bind readable content to its length-delimited source updates."""
    digest = hashlib.sha256()
    for payload in payloads:
        digest.update(len(payload).to_bytes(4, 'big'))
        digest.update(payload)
    return digest.hexdigest()


def _integer(value, maximum, label):
    if type(value) is not int or not 0 <= value <= maximum:
        raise ValueError('invalid quest ' + label)


def _validate(message):
    """Fail closed before any state changes, including opaque decoded records."""
    properties = message['properties']
    if len(properties) > 3 or len({p['index'] for p in properties}) != len(properties):
        raise ValueError('duplicate or excessive quest properties')
    for prop in properties:
        index = prop['index']
        if index == Q.TITLE_PROPERTY and 'title' in prop and 'raw' not in prop:
            title = prop['title']
            if not isinstance(title['text'], bytes):
                raise ValueError('quest title must be bytes')
            if title['has_ext'] not in (0, 1) or bool(title['has_ext']) != (title['ext'] is not None):
                raise ValueError('invalid quest title extension')
            if title['ext'] is not None and len(title['ext']['params']) > Q.MAP_LIMIT:
                raise ValueError('too many quest title parameters')
            continue
        if index not in Q.PROPERTY_VALUE_TYPE or 'raw' in prop:
            raise ValueError('unsupported quest property')
        _integer(prop['sequence'], 0xffff, 'sequence')
        if len(prop['changes']) > 0xffff:
            raise ValueError('too many quest changes')
        for change in prop['changes']:
            operation = change['type']
            if operation not in (3, 4, 5, 6):
                raise ValueError('unsupported quest operation')
            if operation in (5, 6):
                if change.get('raw', b'') != b'':
                    raise ValueError('invalid quest clear/reset')
                continue
            _integer(change['key'], (1 << 64) - 1, 'key')
            if 'raw' in change or 'raw_value' in change:
                raise ValueError('opaque quest change cannot be authored')
            if operation == 4:
                continue
            if change['value_type'] != Q.PROPERTY_VALUE_TYPE[index] or 'value' not in change:
                raise ValueError('wrong quest value type')
            value = change['value']
            if not isinstance(value['text'], bytes):
                raise ValueError('quest text must be bytes')
            if value['has_ext'] not in (0, 1) or bool(value['has_ext']) != (value['ext'] is not None):
                raise ValueError('invalid quest extension')
            if value['ext'] is not None and len(value['ext']['params']) > Q.MAP_LIMIT:
                raise ValueError('too many quest text parameters')
            if index == 1:
                _integer(value['progress'], 0xffffffff, 'progress')
                _integer(value['goal'], 0xffffffff, 'goal')
                if value['goal'] and value['progress'] > value['goal']:
                    raise ValueError('quest progress exceeds goal')
            elif (len(value['position']) != 3 or
                  any(isinstance(v, bool) or not isinstance(v, (int, float)) or not math.isfinite(v)
                      for v in (*value['position'], value['f_70'], value['f_74']))):
                raise ValueError('invalid quest waypoint position')
    # Reuse the native writer's bounds for every fixed field and text reference.
    try:
        Q.encode(message)
    except (TypeError, OverflowError, struct.error) as error:
        raise ValueError('invalid quest wire field') from error


def _text_out(value):
    value['text'] = value['text'].decode('utf8')
    if value['ext']:
        for param in value['ext']['params']:
            param['key'] = param['key'].decode('utf8')
            param['value'] = param['value'].decode('utf8')


def _text_in(value):
    value['text'] = value['text'].encode('utf8')
    if value['ext']:
        for param in value['ext']['params']:
            param['key'] = param['key'].encode('utf8')
            param['value'] = param['value'].encode('utf8')


def content(message):
    """JSON-safe, readable content; known text fields are UTF-8, never hex blobs."""
    _validate(message)
    result = deepcopy(message)
    for prop in result['properties']:
        if 'title' in prop:
            _text_out(prop['title'])
            continue
        for change in prop['changes']:
            if change['type'] in (5, 6):
                change.pop('raw', None)
            if 'value' not in change:
                continue
            value = change['value']
            value.pop('completed', None)  # derived from progress/goal
            value['text'] = value['text'].decode('utf8')
            if 'position' in value:
                value['position'] = list(value['position'])
            if value['ext']:
                for param in value['ext']['params']:
                    param['key'] = param['key'].decode('utf8')
                    param['value'] = param['value'].decode('utf8')
    return result


def from_content(message):
    result = deepcopy(message)
    for prop in result['properties']:
        if 'title' in prop:
            _text_in(prop['title'])
            continue
        for change in prop['changes']:
            if change['type'] in (5, 6):
                change['raw'] = b''
            if 'value' not in change:
                continue
            value = change['value']
            value['text'] = value['text'].encode('utf8')
            if 'position' in value:
                value['position'] = tuple(value['position'])
            if value['ext']:
                for param in value['ext']['params']:
                    param['key'] = param['key'].encode('utf8')
                    param['value'] = param['value'].encode('utf8')
    _validate(result)
    return result


class State:
    def __init__(self):
        self.maps = {1: {}, 2: {}}
        self.title = None           # property 0: the instance title, if one was sent

    def apply(self, message):
        _validate(message)
        updated = deepcopy(self.maps)
        title = self.title
        for prop in message['properties']:
            if 'title' in prop:
                title = deepcopy(prop['title'])
                continue
            rows = updated[prop['index']]
            for change in prop['changes']:
                operation = change['type']
                if operation == 3:
                    rows[change['key']] = deepcopy(change['value'])
                elif operation == 4:
                    rows.pop(change['key'], None)
                elif operation == 5:
                    rows.clear()
                # Operation 6 resets the replication sequence, not map contents.
        self.maps, self.title = updated, title

    def snapshot(self):
        """Replace both maps, removing stale objectives and waypoints on reconnect."""
        properties = []
        if self.title is not None:
            properties.append({'index': Q.TITLE_PROPERTY, 'title': deepcopy(self.title)})
        for index, rows in self.maps.items():
            changes = [{'type': 5, 'raw': b''}]
            changes.extend({'type': 3, 'key': key, 'value_type': Q.PROPERTY_VALUE_TYPE[index],
                            'value': deepcopy(value)} for key, value in sorted(rows.items()))
            properties.append({'index': index, 'sequence': 0, 'changes': changes})
        return {'properties': properties}


class Timeline:
    def __init__(self, steps):
        self._steps = tuple(from_content(step) for step in steps)
        if not self._steps:
            raise ValueError('empty quest timeline')
        state = State()
        snapshots = []
        for step in self._steps:
            state.apply(step)
            snapshots.append(state.snapshot())
        self._snapshots = tuple(snapshots)

    @classmethod
    def from_payloads(cls, payloads):
        return cls(content(Q.decode(payload)) for payload in payloads)

    def _step(self, step):
        _integer(step, len(self._steps) - 1, 'step')
        return step

    def update(self, step):
        return Q.encode(self._steps[self._step(step)])

    def snapshot(self, step):
        return Q.encode(self._snapshots[self._step(step)])

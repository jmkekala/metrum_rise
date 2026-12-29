# SPDX-License-Identifier: GPL-3.0-or-later

## Which song of the music player plays next (`SOUND-03`), as indices into its song list.
##
## In order it wraps at both ends. Shuffled, every song plays once before any plays again, and
## `previous` goes back through what was played.
extends RefCounted

## The song playing; -1 before the first.
var current := -1
var shuffled := false

var _count := 0
var _rng := RandomNumberGenerator.new()
# Shuffled only: what this round still has to play, the next one last, and what was played.
var _left: Array[int] = []
var _played: Array[int] = []

func _init(count: int, seed_value := -1) -> void:
	_count = count
	if seed_value >= 0:
		_rng.seed = seed_value
	else:
		_rng.randomize()

## Turns shuffling on or off; the song playing stays.
func set_shuffled(on: bool) -> void:
	shuffled = on
	_left.clear()
	_played.clear()
	if on:
		_deal()

## Moves on, and returns the song to play; -1 with an empty list.
func next() -> int:
	if _count == 0:
		return -1
	if not shuffled:
		current = (current + 1) % _count
		return current
	if current >= 0:
		_played.append(current)
	if _left.is_empty():
		_deal()
	# A list of one song has nothing else to deal.
	current = _left.pop_back() if not _left.is_empty() else 0
	return current

## Moves back, and returns the song to play. Shuffled, the first song played stays.
func previous() -> int:
	if _count == 0:
		return -1
	if not shuffled:
		current = posmod(maxi(current, 0) - 1, _count)
	elif not _played.is_empty():
		_left.append(current)
		current = _played.pop_back()
	return current

## Moves to the song `index`, which the player chose. Shuffled, this round does not play it again.
func go_to(index: int) -> int:
	if shuffled and index != current:
		if current >= 0:
			_played.append(current)
		_left.erase(index)
	current = index
	return current

# Every song but the one playing, in random order.
func _deal() -> void:
	for index in _count:
		if index != current:
			_left.append(index)
	for index in range(_left.size() - 1, 0, -1):
		var other := _rng.randi_range(0, index)
		var held := _left[index]
		_left[index] = _left[other]
		_left[other] = held

# SPDX-License-Identifier: GPL-3.0-or-later

## The economy window's Population: the residents by age, the households on food aid, how happy the city's
## families are and yesterday's changes
## (`get_population_overview`).
extends VBoxContainer

const Sheet := preload("res://scripts/ui/economy/sheet.gd")
const Meter := preload("res://scripts/ui/economy/meter.gd")
const DayRange := preload("res://scripts/ui/economy/day_range.gd")
const UIStyle := preload("res://scripts/ui/ui_style.gd")
const GROUPS := [["children", "Children, under 18", "b"], ["adults", "Adults, 18 to 64", "a"], ["elders", "Elders, 65 and over", "c"]]
# Yesterday's counts: those that change the number of people, with their sign, and the others.
const CHANGES := [["arrived", "Moved in", 1], ["born", "Born", 1], ["departed", "Moved out", -1], ["died", "Died", -1]]
const EVENTS := [["came_of_age", "Came of age"], ["retired", "Retired"],
	["fell_ill", "Fell ill"], ["recovered", "Recovered"], ["died_without_care", "Died without care"], ["buried_in_city", "Buried in the city"], ["buried_outside", "Buried outside the city"]]
# How happy the city is: the figure's key, its name and what it says in full (docs/happiness.md).
const HAPPINESS := [
	["happiness", "Happiness", "The mean of all families, from 0 to 100.\nFamilies that left unhappy or homeless in the last ten days count as 0.\nA happy city draws newcomers faster, an unhappy one slower."],
	["unhappy_percent", "Unhappy families", "Families with a happiness under 40."],
	["left_in_ten_days", "Left in 10 days", "Families that left the city because they were unhappy or had no home."]]

var _people: Array[Label]
var _age: Array[Label]
var _aid: Array[Label]
var _happiness: Dictionary[String, Label] = {}
var _bar := Meter.new(20.0)
var _counts: Array[Label] = []
var _shares: Array[Label] = []
var _change: Label
var _rows: Dictionary[String, Label] = {}


func _init() -> void:
	add_theme_constant_override("separation", 0)
	var head := Sheet.across(36.0)
	Sheet.band(self, "Head", head)
	_people = Sheet.figure(head, "Big")
	_people[1].text = "People"
	_age = Sheet.figure(head, "Stat")
	_age[1].text = "Mean age"
	_aid = Sheet.figure(head, "Stat")
	_aid[1].text = "On food aid"
	var feelings := Sheet.across()
	for row: Array in HAPPINESS:
		var figure := Sheet.figure(feelings, "Stat")
		figure[1].text = row[1]
		_happiness[row[0]] = figure[0]
		# As wide as the age groups below.
		var box: Control = figure[0].get_parent()
		box.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		box.custom_minimum_size.x = Sheet.px(200.0)
		box.tooltip_text = row[2]
		box.mouse_filter = Control.MOUSE_FILTER_PASS
	Sheet.band(self, "RuledHead", feelings)
	var ages := Sheet.down(13.0)
	ages.add_child(_bar)
	var groups := Sheet.across()
	for group: Array in GROUPS:
		var box := Sheet.down()
		box.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		box.custom_minimum_size.x = Sheet.px(200.0)
		_counts.append(Sheet.label("", "Stat"))
		_shares.append(Sheet.label("", "Cap"))
		box.add_child(_counts[-1])
		box.add_child(DayRange.swatch(group[2], group[1], "Cap"))
		box.add_child(_shares[-1])
		groups.add_child(box)
	ages.add_child(groups)
	Sheet.band(self, "RuledHead", ages)
	var sides := Sheet.columns(self)
	_change = Sheet.heading(sides[0], "Yesterday")
	Sheet.heading(sides[1], " ")
	for row in CHANGES:
		_rows[row[0]] = Sheet.row(sides[0], row[1])
	for row in EVENTS:
		_rows[row[0]] = Sheet.row(sides[1], row[1])


func fill(population: Dictionary) -> void:
	var all := 0
	for group: Array in GROUPS:
		all += int(population.get(group[0], 0))
	_people[0].text = UIStyle.thousands(all)
	_age[0].text = "%d" % roundi(float(population.get("mean_age", 0.0)))
	# A tenth of a percent: a well-run city has few of them.
	var aided := int(population.get("on_food_aid", 0))
	_aid[0].text = "%s %s (%.1f%%)" % [UIStyle.thousands(aided), "household" if aided == 1 else "households",
		100.0 * aided / maxi(int(population.get("households", 0)), 1)]
	for key in _happiness:
		var value: Variant = population.get(key)
		_happiness[key].text = "–" if value == null else UIStyle.thousands(int(value)) + ("%" if key == "unhappy_percent" else "")
	var parts: Array[Array] = []
	for i in GROUPS.size():
		var count := int(population.get(GROUPS[i][0], 0))
		var share := float(count) / maxi(all, 1)
		_counts[i].text = UIStyle.thousands(count)
		_shares[i].text = "%d%%" % roundi(share * 100.0)
		parts.append([share, GROUPS[i][2]])
	_bar.parts = parts
	var change := 0
	for row in CHANGES:
		var count := int(population.get(row[0], 0)) * int(row[2])
		change += count
		_rows[row[0]].text = Sheet.signed_count(count)
	_change.text = Sheet.signed_count(change)
	for row in EVENTS:
		_rows[row[0]].text = UIStyle.thousands(int(population.get(row[0], 0)))

# SPDX-License-Identifier: GPL-3.0-or-later

## The economy window's Budget: the treasury, the net, income against expenses by day, and where each
## came from, from the ledger's closed days (`get_economy_overview`).
extends VBoxContainer

const Sheet := preload("res://scripts/ui/economy/sheet.gd")
const Meter := preload("res://scripts/ui/economy/meter.gd")
const DayChart := preload("res://scripts/ui/economy/day_chart.gd")
const DayRange := preload("res://scripts/ui/economy/day_range.gd")
# Each part's field, name, and the parts of it.
const INCOME := [
	["tax_income", "Taxes", [["income_tax", "Income tax"], ["household_vat", "VAT"], ["property_tax", "Property tax"],
		["business_profit_tax", "Business profit tax"]]],
	["utility_service_revenue", "Services", []],
	["hospital_fees", "Hospital fees", []],
]
const EXPENSES := [
	["construction_service_costs", "Construction and upkeep", []],
	["city_wages", "City wages", []],
	["benefits", "Benefits", [["pensions", "Pensions"], ["child_support", "Child support"], ["unemployment_benefits", "Unemployment"],
		["food_aid", "Food aid"]]],
	["fuel_input_purchases", "Fuel and supplies", []],
	["imports_owa", "Power from outside", []],
]

var day_range := DayRange.new()

var _treasury: Array[Label]
var _net: Array[Label]
var _chart := DayChart.new(158.0)
var _chart_band: Control
var _totals: Array[Label] = []
# By field: the value's label, the bar and the block they are in.
var _values: Dictionary[String, Label] = {}
var _bars: Dictionary[String, Meter] = {}
var _blocks: Dictionary[String, Control] = {}
var _expenses: VBoxContainer
# The days the expenses are sorted for.
var _sorted := PackedInt64Array()


func _init() -> void:
	add_theme_constant_override("separation", 0)
	var head := Sheet.across(36.0)
	Sheet.band(self, "Head", head)
	_treasury = Sheet.figure(head, "Big")
	_treasury[1].text = "Treasury"
	_net = Sheet.figure(head, "Stat")
	head.add_child(day_range)
	var graph := Sheet.down(4.0)
	DayRange.key(graph, [["text", "Income"], ["bad", "Expenses"]])
	graph.add_child(_chart)
	_chart_band = Sheet.band(self, "Row", graph)
	var sides := Sheet.columns(self)
	_totals = [Sheet.heading(sides[0], "Income"), Sheet.heading(sides[1], "Expenses")]
	_add_parts(sides[0], INCOME, "text")
	_expenses = Sheet.down()
	sides[1].add_child(_expenses)
	_add_parts(_expenses, EXPENSES, "bad")


func _add_parts(side: Control, parts: Array, colour: String) -> void:
	for part: Array in parts:
		var block := Sheet.down()
		side.add_child(block)
		_blocks[part[0]] = block
		var box := Sheet.down(3.0)
		Sheet.band(block, "Row", box)
		var line := Sheet.across()
		var name := Sheet.label(part[1], "Key")
		name.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		line.add_child(name)
		var value := Sheet.label("", "Value")
		line.add_child(value)
		box.add_child(line)
		_values[part[0]] = value
		var bar := Meter.new()
		bar.set_meta(&"colour", colour)
		box.add_child(bar)
		_bars[part[0]] = bar
		for below: Array in part[2]:
			_values[below[0]] = _add_below(block, below[1])


func _add_below(block: Control, title: String) -> Label:
	var line := Sheet.across()
	var step := Control.new()
	step.custom_minimum_size.x = Sheet.px(16.0)
	line.add_child(step)
	var name := Sheet.label(title, "Cap")
	name.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	line.add_child(name)
	var value := Sheet.label("", "SubValue")
	line.add_child(value)
	Sheet.band(block, "Plain", line)
	return value


## Shows the closed days `entries` and the current treasury of `overview`.
func fill(overview: Dictionary, entries: Array) -> void:
	_treasury[0].text = Sheet.money(float(overview.get("treasury", 0.0)))
	_net[0].text = Sheet.signed_money(Sheet.sum(entries, "net"))
	_net[1].text = "Net" if entries.size() < 2 else "Net in %d days" % entries.size()
	_totals[0].text = Sheet.money(Sheet.sum(entries, "income"))
	_totals[1].text = Sheet.money(Sheet.sum(entries, "expenses"))
	var most := 1.0
	for field in _bars:
		most = maxf(most, Sheet.sum(entries, field))
	for field in _values:
		var total := Sheet.sum(entries, field)
		# An expense paid back.
		_values[field].text = "+" + Sheet.money(-total) if roundi(total) < 0 else Sheet.money(total)
		if _bars.has(field):
			_bars[field].parts = [[maxf(total, 0.0) / most, _bars[field].get_meta(&"colour")]] as Array[Array]
	var days := Sheet.days_of(entries)
	if days != _sorted or days.is_empty():
		_sorted = days
		var order := EXPENSES.map(func(part: Array) -> String: return part[0])
		order.sort_custom(func(a: String, b: String) -> bool: return Sheet.sum(entries, a) > Sheet.sum(entries, b))
		for i in order.size():
			_expenses.move_child(_blocks[order[i]], i)
	_chart_band.visible = not entries.is_empty()
	_chart.show_columns(days, [["text", Sheet.series(entries, "income")]], [["bad", Sheet.series(entries, "expenses")]], Sheet.short_money,
		func(day: int) -> Array: return [["Income", Sheet.money(entries[day]["income"])], ["Expenses", Sheet.money(entries[day]["expenses"])],
			["Net", Sheet.signed_money(entries[day]["net"])], ["Treasury", Sheet.money(entries[day]["treasury"])]])

# SPDX-License-Identifier: GPL-3.0-or-later

## The economy window's Services: the electricity the city makes and buys, its funding and what it
## costs and brings in. It is the only service with figures yet.
extends VBoxContainer

const Sheet := preload("res://scripts/ui/economy/sheet.gd")
const DayChart := preload("res://scripts/ui/economy/day_chart.gd")
const DayRange := preload("res://scripts/ui/economy/day_range.gd")
const ELECTRICITY := "electricity"
const FUNDING_STEP := 0.05

signal funding_chosen(service: String, share: float)

var day_range := DayRange.new()

var _own: Array[Label]
var _used: Array[Label]
var _chart := DayChart.new(228.0)
var _chart_band: Control
var _funding: Label
var _slider := Sheet.slider(0.0, 1.0, FUNDING_STEP)
var _net: Label
var _rows: Dictionary[String, Label] = {}


func _init() -> void:
	add_theme_constant_override("separation", 0)
	var head := Sheet.across(36.0)
	Sheet.band(self, "Head", head)
	_own = Sheet.figure(head, "Big")
	_own[1].text = "of the electricity is the city's own"
	_used = Sheet.figure(head, "Stat")
	_used[1].text = "Used"
	head.add_child(day_range)
	var graph := Sheet.down(4.0)
	DayRange.key(graph, [["a", "Own plants"], ["b", "Bought from outside"]])
	graph.add_child(_chart)
	_chart_band = Sheet.band(self, "Row", graph)
	var sides := Sheet.columns(self)
	_funding = Sheet.heading(sides[0], "Funding")
	Sheet.band(sides[0], "Plain", _slider)
	_slider.mouse_filter = Control.MOUSE_FILTER_STOP
	_slider.value_changed.connect(_on_slider)
	var gap := Control.new()
	gap.custom_minimum_size.y = Sheet.px(8.0)
	sides[0].add_child(gap)
	for row: Array in [["power_produced", "Generated"], ["coal_consumed", "Fuel burned"], ["coal_inventory", "Fuel left"]]:
		_rows[row[0]] = Sheet.row(sides[0], row[1])
	_net = Sheet.heading(sides[1], "Net")
	for row: Array in [["electricity_fuel_cost", "Fuel and machinery"], ["electricity_wage_cost", "Wages"], ["own_use", "Power it used itself"],
			["electricity_revenue", "Power sold"]]:
		_rows[row[0]] = Sheet.row(sides[1], row[1])


func _on_slider(share: float) -> void:
	_funding.text = "%d%%" % roundi(share * 100.0)
	funding_chosen.emit(ELECTRICITY, share)


## Shows the closed days `entries` and the funding of `overview`.
func fill(overview: Dictionary, entries: Array) -> void:
	for service: Dictionary in overview.get("services", []):
		if service.get("id", "") == ELECTRICITY:
			Sheet.follow(_slider, float(service.get("funding", 1.0)))
	_funding.text = "%d%%" % roundi(_slider.value * 100.0)
	var own := Sheet.sum(entries, "power_consumed")
	var bought := Sheet.sum(entries, "power_unmet")
	var used := own + bought
	_own[0].get_parent().visible = used > 0.0
	if used > 0.0:
		var share := roundi(own / used * 100.0)
		# All of it only when nothing was bought.
		_own[0].text = "%d%%" % (mini(share, 99) if bought > 0.0 else share)
	_used[0].text = Sheet.amount(used, "kWh")
	_rows["power_produced"].text = Sheet.amount(Sheet.sum(entries, "power_produced"), "kWh")
	_rows["coal_consumed"].text = Sheet.amount(Sheet.sum(entries, "coal_consumed"), "kg")
	_rows["coal_inventory"].text = Sheet.amount(0.0 if entries.is_empty() else float(entries[-1].get("coal_inventory", 0.0)), "kg")
	var fuel := Sheet.sum(entries, "electricity_fuel_cost")
	var wages := Sheet.sum(entries, "electricity_wage_cost")
	var sold := Sheet.sum(entries, "electricity_revenue")
	var net := Sheet.sum(entries, "electricity_net")
	# The ledger keeps it only inside the net.
	var own_use := sold - fuel - wages - net
	_net.text = Sheet.signed_money(net)
	_rows["electricity_fuel_cost"].text = Sheet.signed_money(-fuel)
	_rows["electricity_wage_cost"].text = Sheet.signed_money(-wages)
	_rows["own_use"].text = Sheet.signed_money(-own_use)
	_rows["own_use"].get_parent().get_parent().visible = roundi(own_use) != 0
	_rows["electricity_revenue"].text = Sheet.signed_money(sold)
	_chart_band.visible = not entries.is_empty()
	_chart.show_columns(Sheet.days_of(entries), [["a", Sheet.series(entries, "power_consumed")], ["b", Sheet.series(entries, "power_unmet")]], [],
		Sheet.short_energy, func(day: int) -> Array:
			var made := float(entries[day]["power_consumed"])
			var extra := float(entries[day]["power_unmet"])
			return [["Own plants", Sheet.amount(made, "kWh")], ["Bought", Sheet.amount(extra, "kWh")], ["Used", Sheet.amount(made + extra, "kWh")]])

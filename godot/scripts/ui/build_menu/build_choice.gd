# SPDX-License-Identifier: GPL-3.0-or-later

## A row of words of which one is chosen. `select` marks without a signal, as OptionButton's does.
extends HBoxContainer

const Option = preload("res://scripts/ui/build_menu/build_option.gd")

signal item_selected(index: int)

## The chosen one's index.
var selected := 0
var _buttons: Array[Button] = []

func _init() -> void:
	add_theme_constant_override("separation", 0)

func add_item(title: String, picture: Texture2D = null) -> Button:
	var index := _buttons.size()
	var button := Option.make(title, picture)
	button.pressed.connect(func() -> void:
		select(index)
		item_selected.emit(index))
	add_child(button)
	_buttons.append(button)
	select(selected)
	return button

func select(index: int) -> void:
	selected = index
	for i in _buttons.size():
		_buttons[i].chosen = i == index

func button(index: int) -> Button:
	return _buttons[index]

// SPDX-License-Identifier: GPL-3.0-or-later

//! Corner lots and corner assets (`ZONE-15` round C1): a lot fronts a side street when every
//! cell of that side column holds whole frontage to it (rule C1, one shared cell grid); a corner
//! asset declares the side (`corner_side`) and grows only on a corner lot of exactly its size
//! with a road there, in the orientation its hand needs; lot and building record the side street,
//! saved; a removed side street removes the corner building as a removed front road does.



mod streets;

# SPDX-License-Identifier: GPL-3.0-or-later
"""Where each picture lies in the 1024 px atlas, shared by bake.py and build.py. Blender frame before the model was centred."""
body = lambda n: not n.startswith(("brush", "wheel")) and n != "ground"
KX, KF = 200., 167.
Y0, Z0 = -1.65, .20                                                    # the side pictures' low corner
#        name: left, bottom (px from the atlas's lower left), width, height
AT = {"left": (4, 656, 784, 364), "right": (4, 288, 784, 364), "front": (794, 716, 226, 304), "back": (794, 408, 226, 304), "top": (4, 8, 784, 272),
      "wheel": (794, 292, 112, 112), "brush_top": (794, 148, 140, 140), "brush_side": (794, 88, 226, 56)}
SW = (912, 292)                                                        # swatches: 5 columns of 20 px, up
# name: width, height, look, up, middle of the picture, metres across, which objects
VIEWS = {"left": (784, 364, (-1, 0, 0), (0, 0, 1), (0, Y0+1.96, Z0+.91), 3.92, body), "right": (784, 364, (1, 0, 0), (0, 0, 1), (0, Y0+1.96, Z0+.91), 3.92, body),
         "front": (226, 304, (0, 1, 0), (0, 0, 1), (0, 0, Z0+304/KF/2), 226/KF, body), "back": (226, 304, (0, -1, 0), (0, 0, 1), (0, 0, Z0+304/KF/2), 226/KF, body),
         "top": (784, 272, (0, 0, -1), (-1, 0, 0), (0, Y0+1.96, 0), 3.92, body), "wheel": (112, 112, (-1, 0, 0), (0, 0, 1), (0, -.50, .35), .72, lambda n: n == "wheel_front_left"),
         "brush_top": (140, 140, (0, 0, -1), (0, 1, 0), (.475, -1.9, 0), .94, lambda n: n in ("brush_left", "brush_bristles_left", "brush_arm_left")),
         "brush_side": (226, 56, (0, 1, 0), (0, 0, 1), (.475, 0, .14), 1.13, lambda n: n == "brush_bristles_left")}

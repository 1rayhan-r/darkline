# dmgbuild settings for the installer window (Hex's packaging/macos/dmg/layout.py). render.sh
# builds a throwaway image with these only to take its .DS_Store; .github/release/make-dmg.sh
# puts that file and background.tiff beside the app and the Applications link.
# The .DS_Store finds the background by the volume's name and its path, /.background.tiff.
# Finder measures window_rect from the bottom of the screen, and its height includes the title
# bar. The positions are the icons' centres; background.ts draws the arrow between them.
import os.path

app = os.path.basename(defines["app"])
files = [defines["app"]]
symlinks = {"Applications": "/Applications"}
background = defines["background"]
window_rect = ((200, 368), (660, 432))
default_view = "icon-view"
show_status_bar = False
show_tab_view = False
show_toolbar = False
show_pathbar = False
show_sidebar = False
icon_size = 128
text_size = 13
icon_locations = {app: (170, 178), "Applications": (490, 178)}

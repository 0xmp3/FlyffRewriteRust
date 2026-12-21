"""The checkout the breaks are applied to, and the path prefixes the set files use."""
import os

HERE = os.path.dirname(os.path.abspath(__file__))
# BREAKS_ROOT names another checkout; the default is the one this script sits in (<root>/tools/breaks/)
ROOT = os.environ.get("BREAKS_ROOT", os.path.dirname(os.path.dirname(HERE))).replace("\\", "/").rstrip("/") + "/"

G = ROOT + "crates/flyff-game/src/"
R = ROOT + "crates/flyff-rules/src/"
P = G + "item/pets/"
GH = G + "social/guild/"
GW = GH + "war/"
SR = G + "event/secret_room/"
TX = G + "event/tax/"

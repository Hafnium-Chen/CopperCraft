# Adds the copper pours listed in <board>.zones.json and fills them. Run with KiCad's own Python:
#   /Applications/KiCad/KiCad.app/Contents/Frameworks/Python.framework/Versions/3.9/bin/python3 fill.py board.kicad_pcb
import json, sys
import pcbnew

path = sys.argv[1]
board = pcbnew.LoadBoard(path)
mm = pcbnew.FromMM
inset = 0.4
box = board.GetBoardEdgesBoundingBox()
x0, y0, x1, y1 = box.GetLeft() + mm(inset), box.GetTop() + mm(inset), box.GetRight() - mm(inset), box.GetBottom() - mm(inset)
for z in json.load(open(path + ".zones.json")):
    zone = pcbnew.ZONE(board)
    zone.SetLayer(board.GetLayerID(z["layer"]))
    zone.SetNet(board.FindNet(z["net"]))
    ol = zone.Outline(); ol.NewOutline()
    for x, y in ((x0, y0), (x1, y0), (x1, y1), (x0, y1)): ol.Append(int(x), int(y))
    zone.SetLocalClearance(mm(0.2))
    zone.SetMinThickness(mm(0.15))
    zone.SetThermalReliefGap(mm(0.25))
    zone.SetThermalReliefSpokeWidth(mm(0.25))
    zone.SetPadConnection(pcbnew.ZONE_CONNECTION_THERMAL)
    zone.SetIslandRemovalMode(pcbnew.ISLAND_REMOVAL_MODE_ALWAYS)
    board.Add(zone)
pcbnew.ZONE_FILLER(board).Fill(board.Zones())
pcbnew.SaveBoard(path, board)
print("filled", len(board.Zones()), "zones")

# Inject KiCad stock 3D models into an exported board and dump absolute pad positions (mm, y up).
import json, math, re, sys
src, dst, pads_out = sys.argv[1:4]
D = "${KICAD10_3DMODEL_DIR}/"
MODELS = {
    "R_0402_1005Metric": "Resistor_SMD.3dshapes/R_0402_1005Metric.step",
    "C_0402_1005Metric": "Capacitor_SMD.3dshapes/C_0402_1005Metric.step",
    "LED_0603_1608Metric": "LED_SMD.3dshapes/LED_0603_1608Metric.step",
    "C_0805_2012Metric": "Capacitor_SMD.3dshapes/C_0805_2012Metric.step",
    "SOT-23-5": "Package_TO_SOT_SMD.3dshapes/SOT-23-5.step",
    "SOT-23-3": "Package_TO_SOT_SMD.3dshapes/SOT-23-3.step",
    "TSSOP-28_4.4mm_P0.65mm": "Package_SO.3dshapes/TSSOP-28_4.4x9.7mm_P0.65mm.step",
    "SOIC-8_3.9mm_P1.27mm": "Package_SO.3dshapes/SOIC-8_3.9x4.9mm_P1.27mm.step",
    "PinHeader_2x05_P2.54mm": "Connector_PinHeader_2.54mm.3dshapes/PinHeader_2x05_P2.54mm_Vertical.step",
    "JST_PH_S4B-PH-K_1x04_P2.00mm_Horizontal": "Connector_JST.3dshapes/JST_PH_S4B-PH-K_1x04_P2.00mm_Horizontal.step",
    "SW_Push_6mm": "Button_Switch_THT.3dshapes/SW_PUSH_6mm_H5mm.step",
    "Crystal_SMD_3225-4Pin_3.2x2.5mm": "Crystal.3dshapes/Crystal_SMD_3225-4Pin_3.2x2.5mm.step",
    "USB_C_Receptacle_16P_GCT_USB4105_verify": "Connector_USB.3dshapes/USB_C_Receptacle_GCT_USB4105-xx-A_16P_TopMnt_Horizontal.step",
}
OFFSET = {"SW_Push_6mm": (-3.25, 2.25, 0), "USB_C_Receptacle_16P_GCT_USB4105_verify": (0, -4.045, 0)}  # footprint -> (x, y, z) model offset if our origin differs
text = open(src).read()
lines = text.split("\n")
out, pads = [], {}
i = 0
# Footprints start with a tab + "(footprint" and end at the matching tab + ")".
while i < len(lines):
    l = lines[i]
    m = re.match(r'\t\(footprint "[^:]*:(.*)"', l)
    if not m:
        out.append(l); i += 1; continue
    name = re.sub(r"_\d+$", "", m.group(1))
    j = i
    while lines[j] != "\t)":
        j += 1
    block = lines[i:j]
    body = "\n".join(block)
    at = re.search(r'\n\t\t\(at ([-\d.]+) ([-\d.]+)(?: ([-\d.]+))?\)', body)
    fx, fy, fr = float(at.group(1)), float(at.group(2)), float(at.group(3) or 0)
    ref = re.search(r'\(property "Reference" "([^"]*)"', body).group(1)
    th = math.radians(fr)
    for pm in re.finditer(r'\(pad "([^"]*)" (\w+) \w+\s*\(at ([-\d.]+) ([-\d.]+)', body):
        px, py = float(pm.group(3)), float(pm.group(4))
        ax = fx + px * math.cos(th) + py * math.sin(th)
        ay = fy - px * math.sin(th) + py * math.cos(th)
        pads.setdefault(f"{ref}.{pm.group(1)}", [round(ax, 4), round(-ay, 4)])
    if ref[:1] in "RCDYQ":
        k = body.find('(property "Reference"')
        e = body.find('(layer "F.SilkS")', k)
        if k >= 0 and e >= 0:
            body = body[:e] + '(layer "F.SilkS") (hide yes)' + body[e + len('(layer "F.SilkS")'):]
        body = body.replace('(fp_text user "' + ref + '"', '(fp_text user ""')
        block = body.split("\n")
    out.extend(block)
    if name in MODELS:
        ox, oy, oz = OFFSET.get(name, (0, 0, 0))
        out += [f'\t\t(model "{D}{MODELS[name]}"', f'\t\t\t(offset (xyz {ox} {oy} {oz}))',
                '\t\t\t(scale (xyz 1 1 1))', '\t\t\t(rotate (xyz 0 0 0))', '\t\t)']
    else:
        print("no model:", name, file=sys.stderr)
    out.append(lines[j]); i = j + 1
open(dst, "w").write("\n".join(out))
json.dump(pads, open(pads_out, "w"), indent=0)
print(len(pads), "pads")

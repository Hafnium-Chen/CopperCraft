# Blender models, lights and renders the board that layout.py made; splash.py runs both.
# blender -b --factory-startup --python scene.py -- <dir> <out.png> <samples> [percent]
import bpy, json, math, sys
from mathutils import Vector
D, OUT, N, *rest = sys.argv[sys.argv.index("--") + 1:]
bpy.ops.wm.read_factory_settings(use_empty=True)
V = dict(az=-112, el=35, dist=112, lens=58, target=(4, 1, 0), focus=(5, -3, 1.5), f=9, shift=(-.19, -.02), ex=0.6)
lin = lambda h: tuple(((int(h[i:i+2], 16) / 255 + .055) / 1.055) ** 2.4 for i in (1, 3, 5))
def mat(name, c, metal=0, rough=.5, coat=0):
    m = bpy.data.materials.new(name); m.use_nodes = True; b = m.node_tree.nodes["Principled BSDF"]
    b.inputs["Base Color"].default_value = (*c, 1); b.inputs["Metallic"].default_value = metal; b.inputs["Roughness"].default_value = rough
    b.inputs["Coat Weight"].default_value = coat; b.inputs["Coat Roughness"].default_value = .08; return m
def grain(m, scale, strength):
    nt = m.node_tree; n = nt.nodes.new("ShaderNodeTexNoise"); n.inputs["Scale"].default_value = scale; b = nt.nodes.new("ShaderNodeBump")
    tc = nt.nodes.new("ShaderNodeTexCoord"); nt.links.new(tc.outputs["Object"], n.inputs["Vector"])
    b.inputs["Strength"].default_value = strength; b.inputs["Distance"].default_value = .02
    nt.links.new(n.outputs[0], b.inputs["Height"]); nt.links.new(b.outputs[0], nt.nodes["Principled BSDF"].inputs["Normal"]); return m
EPOXY = grain(mat("epoxy", (.016, .016, .018), 0, .45), 14, .15); TIN = mat("tin", (.8, .8, .78), 1, .28); GOLD = mat("gold", (1, .68, .33), 1, .24)
CAP = mat("cap", (.24, .13, .065), 0, .5); RES = mat("res", (.012, .012, .014), 0, .4); STEEL = grain(mat("steel", (.6, .6, .6), 1, .33), 3, .05)
PLASTIC = mat("plastic", (.012, .012, .013), 0, .5); COIL = grain(mat("coil", (.05, .05, .052), .2, .55), 10, .3); FR4 = mat("fr4", (.09, .13, .06), 0, .6); CORE = mat("ferrite", (.02, .02, .022), 0, .6)
def tex(nt, f):
    t = nt.nodes.new("ShaderNodeTexImage"); t.image = bpy.data.images.load(f"{D}/{f}"); t.image.colorspace_settings.name = "Non-Color"; return t
# board
def box(x, y, z, w, h, t, m, bevel=0.0):
    bpy.ops.mesh.primitive_cube_add(size=1, location=(x, y, z + t / 2)); o = bpy.context.object; o.scale = (w, h, t); bpy.ops.object.transform_apply(location=False, scale=True)
    o.data.materials.append(m)
    if bevel: b = o.modifiers.new("b", "BEVEL"); b.width = bevel; b.segments = 3; bpy.ops.object.shade_smooth_by_angle() if hasattr(bpy.ops.object, "shade_smooth_by_angle") else None
    return o
def cyl(x, y, z, r, t, m, bevel=0.0, v=48):
    bpy.ops.mesh.primitive_cylinder_add(radius=r, depth=t, location=(x, y, z + t / 2), vertices=v); o = bpy.context.object; o.data.materials.append(m)
    if bevel: b = o.modifiers.new("b", "BEVEL"); b.width = bevel; b.segments = 3
    bpy.ops.object.shade_smooth_by_angle(); return o
parts = json.load(open(f"{D}/layout.json"))
body = box(0, 0, -1.6, 100, 62, 1.59, FR4)
bpy.ops.mesh.primitive_plane_add(size=1, location=(0, 0, 0)); top = bpy.context.object; top.scale = (100, 62, 1)
top.data.materials.append(MASK := mat("mask", lin("#0c4434"), 0, .27, 1))
nt = MASK.node_tree; bs = nt.nodes["Principled BSDF"]; cu, silk, pad = (tex(nt, f + ".png") for f in ("cu", "silk", "pad"))
def mix(fac, a, b, kind="RGBA"):
    n = nt.nodes.new("ShaderNodeMix"); n.data_type = kind; i = {"RGBA": (6, 7, 2), "FLOAT": (2, 3, 0)}[kind]; nt.links.new(fac, n.inputs[0])
    for k, v in zip(i, (a, b)):
        if hasattr(v, "is_output"): nt.links.new(v, n.inputs[k])
        else: n.inputs[k].default_value = v
    return n.outputs[i[2]]
c = mix(cu.outputs[0], (*[v * .9 for v in lin("#0c4434")], 1), (*[v * 1.0 for v in lin("#1b7a56")], 1)); c = mix(silk.outputs[0], c, (.8, .79, .74, 1)); c = mix(pad.outputs[0], c, (1, .68, .33, 1)); nt.links.new(c, bs.inputs["Base Color"])
nt.links.new(pad.outputs[0], bs.inputs["Metallic"])
r = mix(silk.outputs[0], .27, .7, "FLOAT"); nt.links.new(r, bs.inputs["Roughness"])
sub = nt.nodes.new("ShaderNodeMath"); sub.operation = "SUBTRACT"; sub.inputs[0].default_value = 1
both = nt.nodes.new("ShaderNodeMath"); both.operation = "MAXIMUM"; nt.links.new(pad.outputs[0], both.inputs[0]); nt.links.new(silk.outputs[0], both.inputs[1]); nt.links.new(both.outputs[0], sub.inputs[1]); nt.links.new(sub.outputs[0], bs.inputs["Coat Weight"])
bp = nt.nodes.new("ShaderNodeBump"); bp.inputs["Distance"].default_value = .05; bp.inputs["Strength"].default_value = .6; nt.links.new(cu.outputs[0], bp.inputs["Height"]); nt.links.new(bp.outputs[0], bs.inputs["Normal"]); nt.links.new(bp.outputs[0], bs.inputs["Coat Normal"])
def decal(p, f, z):
    bpy.ops.mesh.primitive_plane_add(size=1, location=(p["x"], p["y"], z + .006)); o = bpy.context.object; o.scale = (p["w"] * .97, p["h"] * .97, 1)
    m = mat("laser", (.55, .55, .54), 0, .8); t = tex(m.node_tree, f); m.node_tree.links.new(t.outputs[0], m.node_tree.nodes["Principled BSDF"].inputs["Alpha"]); o.data.materials.append(m)
protos = {}
def passive(p):
    k = p["kind"]
    if k not in protos:
        b = box(0, 0, .03, .95, .78, .55 if k == "cap" else .35, CAP if k == "cap" else RES, .03); e = [box(s * .62, 0, .02, .36, .82, .58 if k == "cap" else .38, TIN, .05) for s in (-1, 1)]
        for o in (b, *e):
            bpy.context.view_layer.objects.active = o; bpy.ops.object.select_all(action="DESELECT"); o.select_set(True); bpy.ops.object.modifier_apply(modifier="b"); bpy.ops.object.transform_apply(location=True)
        for o in (b, *e): o.select_set(True)
        bpy.context.view_layer.objects.active = b; bpy.ops.object.join(); protos[k] = b.data; bpy.data.objects.remove(b)
    o = bpy.data.objects.new(k, protos[k]); o.location = (p["x"], p["y"], 0); o.rotation_euler.z = math.radians(p["r"]); bpy.context.collection.objects.link(o)
def lead(x, y, s, vert, L, w, t):
    # gull wing: foot, riser, shoulder
    for a, l, z, h in ((L * .72, L * .56, .02, .13), (L * .42, .13, .02, t * .5), (L * .18, L * .5, t * .5 - .11, .13)):
        box(x + (0 if vert else s * a), y + (s * a if vert else 0), z, w if vert else l, l if vert else w, h, TIN, .03)
for p in parts:
    k, x, y = p["kind"], p["x"], p["y"]
    if k in ("cap", "res"): passive(p); continue
    if k == "hole": cyl(x, y, .001, 1.6, .002, mat("dark", (.002, .002, .002), 0, 1)); continue
    if k == "header":
        box(x, y, .1, p["n"] * 2.54, 5.08, 2.5, PLASTIC, .15)
        for i in range(p["n"]):
            for j in (-1, 1): box(x + (i - (p["n"] - 1) / 2) * 2.54, y + j * 1.27, 0, .64, .64, 8.5, GOLD, .12)
        continue
    w, h, t = p["w"], p["h"], p["t"]
    if k in ("bga", "qfn"):
        if k == "bga": box(x, y, .12, w, h, .35, FR4, .05); box(x, y, .45, w - .5, h - .5, t - .3, EPOXY, .12); z = .45 + t - .3
        else: box(x, y, .04, w, h, t, EPOXY, .06); z = t + .04
    elif k == "qfp":
        box(x, y, .12, w, h, t, EPOXY, .12); z = t + .12
        for n, pitch, vert in p["rows"]:
            for i in range(n):
                o = (i - (n - 1) / 2) * pitch
                for s in (-1, 1): lead(x + (o if vert else s * w / 2), y + (s * h / 2 if vert else o), s, vert, p["lead"], pitch * .48, t)
    elif k == "can":
        box(x, y, .03, w, h, t, STEEL, .3)
        for i in range(9):
            for j in range(5): cyl(x - w / 2 + 2 + i * 2, y - h / 2 + 1.7 + j * 1.9, t + .03, .38, .004, mat("h", (.004, .004, .004), 0, 1), v=24)
    elif k == "xtal": box(x, y, .05, w, h, t * .6, GOLD, .1); box(x, y, .05 + t * .6, w - .4, h - .4, t * .35, STEEL, .1)
    elif k == "coil": box(x, y, .05, w, h, t, COIL, .55)
    elif k == "elko":
        box(x, y, .05, w, h, .9, PLASTIC, .3); cyl(x, y, .9, w * .47, t - .9, mat("sleeve", (.55, .56, .58), 1, .3), .35)
    if p.get("mark"): decal(p, "mark.png", z)
    if "png" in p: decal(p, p["png"], z)
sc = bpy.context.scene; sc.world = bpy.data.worlds.new("w"); sc.world.use_nodes = True
sc.world.node_tree.nodes["Background"].inputs[0].default_value = (.02, .02, .022, 1)
T = Vector(V["target"]); az, el = math.radians(V["az"]), math.radians(V["el"])
cp = T + V["dist"] * Vector((math.cos(el) * math.cos(az), math.cos(el) * math.sin(az), math.sin(el)))
bpy.ops.object.camera_add(location=cp); cam = bpy.context.object; sc.camera = cam; cam.rotation_euler = (T - cp).to_track_quat("-Z", "Y").to_euler()
cam.data.lens = V["lens"]; cam.data.clip_start = 1; cam.data.clip_end = 5000; cam.data.shift_x, cam.data.shift_y = V["shift"]
cam.data.dof.use_dof = True; cam.data.dof.focus_distance = (Vector(V["focus"]) - cp).length; cam.data.dof.aperture_fstop = V["f"] / 1000; cam.data.dof.aperture_blades = 7
def area(loc, power, size, sy, color=(1, 1, 1)):
    bpy.ops.object.light_add(type="AREA", location=loc); l = bpy.context.object; l.data.energy = power; l.data.color = color; l.data.shape = "RECTANGLE"; l.data.size = size; l.data.size_y = sy
    l.rotation_euler = (T - Vector(loc)).to_track_quat("-Z", "Y").to_euler()
area((-140, -60, 170), 3.2e5, 160, 110, (1, .96, .9)); area((60, 210, 40), 3.0e5, 260, 60, (.95, .97, 1)); area((190, -10, 50), 1.3e5, 80, 160, (1, .72, .45))
sc.render.engine = "CYCLES"; cy = sc.cycles; cy.samples = int(N); cy.use_denoising = True; cy.max_bounces = 6
sc.render.threads_mode = "FIXED"; sc.render.threads = 2
try:
    pr = bpy.context.preferences.addons["cycles"].preferences; pr.compute_device_type = "METAL"; pr.get_devices()
    for d in pr.devices: d.use = d.type == "METAL"
    cy.device = "GPU"
except Exception as e: print("no GPU", e)
sc.render.film_transparent = True; sc.render.resolution_x, sc.render.resolution_y = 1920, 1080; sc.render.resolution_percentage = int(rest[0]) if rest else 100
sc.view_settings.view_transform = "AgX"; sc.view_settings.look = "AgX - Medium High Contrast"; sc.view_settings.exposure = V["ex"]
sc.render.image_settings.file_format = "PNG"; sc.render.image_settings.color_mode = "RGBA"; sc.render.filepath = OUT
bpy.ops.render.render(write_still=True)

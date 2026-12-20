# Photoreal splash in Blender Cycles, run headless:
#   blender -b --factory-startup --python cycles_scene.py -- <board.glb> <out.png> <variant> [WxH] [samples]
# The board comes from hero_board.py + fill.py + `kicad-cli pcb export glb`; <board>.kicad_pcb.extras.json
# beside it places the laser markings and the RF can, which the GLB export cannot carry.
import bpy, json, math, os, sys
from mathutils import Vector

argv = sys.argv[sys.argv.index("--") + 1:]
GLB, OUT, VARIANT = argv[0], argv[1], argv[2]
W, H = (int(v) for v in (argv[3] if len(argv) > 3 else "1920x1080").split("x"))
SAMPLES = int(argv[4]) if len(argv) > 4 else 384
EXTRAS = json.load(open(GLB[:-4] + ".kicad_pcb.extras.json"))

# Camera: look at `target` (KiCad mm, y down) from azimuth/elevation (deg) at `dist` mm.
VARIANTS = {
    "classic": dict(mask=(0.020, 0.16, 0.055), az=-118, el=34, dist=118, lens=58, target=(46, 33), focus=(46, 33), fstop=8, shift=(-0.17, 0.02), exposure=3.2),
    "onyx":    dict(mask=(0.010, 0.011, 0.013), az=-108, el=30, dist=110, lens=60, target=(46, 33), focus=(46, 33), fstop=7, shift=(-0.16, 0.03), exposure=3.1),
    # blue: the mask leans cyan and the copper and kicker stay cool, or AgX and the warm light read it as violet
    "cobalt":  dict(mask=(0.0, 0.085, 0.30), copper=(0.30, 0.48, 0.80), kick=(0.80, 0.90, 1.0), az=-132, el=24, dist=104, lens=60, target=(46, 33), focus=(46, 33), fstop=8, shift=(-0.15, 0.04), exposure=3.0),
    "cobalt34": dict(mask=(0.0, 0.085, 0.30), copper=(0.30, 0.48, 0.80), kick=(0.80, 0.90, 1.0), az=-118, el=34, dist=118, lens=58, target=(46, 33), focus=(46, 33), fstop=8, shift=(-0.17, 0.02), exposure=3.1),
}
V = VARIANTS[VARIANT]

bpy.ops.wm.read_factory_settings(use_empty=True)
bpy.ops.import_scene.gltf(filepath=GLB)
S = 1000.0  # metres to mm
roots = [o for o in bpy.data.objects if o.parent is None]
for o in roots:
    o.scale = [v * S for v in o.scale]; o.location = [v * S for v in o.location]
bpy.context.view_layer.update()
meshes = [o for o in bpy.data.objects if o.type == "MESH"]
pcb = next(o for o in meshes if o.data.name.endswith("_PCB"))
top = max((o.matrix_world @ Vector(c)).z for o in meshes if "_soldermask" in o.data.name for c in o.bound_box)

def kc(x, y, z=0.0): return Vector((x, -y, top + z))

# ---------- materials ----------
def principled(name, color, metallic=0.0, rough=0.5, coat=0.0, coat_rough=0.05, alpha=1.0, spec=0.5):
    m = bpy.data.materials.new(name); m.use_nodes = True
    b = m.node_tree.nodes["Principled BSDF"]
    b.inputs["Base Color"].default_value = (*color, 1); b.inputs["Metallic"].default_value = metallic
    b.inputs["Roughness"].default_value = rough; b.inputs["Coat Weight"].default_value = coat
    b.inputs["Coat Roughness"].default_value = coat_rough; b.inputs["Alpha"].default_value = alpha
    b.inputs["Specular IOR Level"].default_value = spec
    return m

def bump(m, scale=0.4, strength=0.15):
    """Fine noise bump so flat surfaces break up highlights like real material."""
    nt = m.node_tree; b = nt.nodes["Principled BSDF"]
    n = nt.nodes.new("ShaderNodeTexNoise"); n.inputs["Scale"].default_value = scale; n.inputs["Detail"].default_value = 8
    bp = nt.nodes.new("ShaderNodeBump"); bp.inputs["Strength"].default_value = strength; bp.inputs["Distance"].default_value = 0.02
    nt.links.new(n.outputs["Fac"], bp.inputs["Height"]); nt.links.new(bp.outputs["Normal"], b.inputs["Normal"])
    return m

GOLD = principled("enig", (1.0, 0.70, 0.36), 1.0, 0.22)
# copper under the mask: what shows through is the copper lit through a coloured film, so tint it by the mask
COPPER = principled("copper", V.get("copper") or tuple(0.55 * min(1, m * 5 + 0.05) + 0.45 * c for m, c in zip(V["mask"], (0.9, 0.5, 0.3))), 0.85, 0.32)
MASK = principled("mask", V["mask"], 0.0, 0.25, coat=1.0, coat_rough=0.05, alpha=0.72)
SILK = bump(principled("silk", (0.85, 0.85, 0.82), 0.0, 0.65), 6, 0.3)
FR4 = principled("fr4", tuple(c * 0.6 + 0.02 for c in V["mask"]), 0.0, 0.55)
EPOXY = bump(principled("epoxy", (0.018, 0.018, 0.02), 0.0, 0.42, spec=0.45), 30, 0.08)
TIN = principled("tin", (0.82, 0.82, 0.80), 1.0, 0.28)
ALU = bump(principled("alu", (0.80, 0.81, 0.83), 1.0, 0.32), 4, 0.05)
LASER = principled("laser", (0.27, 0.27, 0.28), 0.0, 0.8, spec=0.25)

for o in meshes:
    n = o.data.name
    if "_via" in n or "_pad" in n: mat = GOLD
    elif "_copper" in n: mat = COPPER
    elif "_soldermask" in n: mat = MASK
    elif "_silkscreen" in n: mat = SILK
    elif o is pcb: mat = FR4
    else: mat = None
    if mat:
        o.data.materials.clear(); o.data.materials.append(mat); continue
    for s in o.material_slots:  # component models: map the STEP colours to real materials
        if not s.material or not s.material.node_tree: continue
        b = s.material.node_tree.nodes.get("Principled BSDF")
        if not b: continue
        r, g, bl, _ = b.inputs["Base Color"].default_value
        lum, sat = (r + g + bl) / 3, max(r, g, bl) - min(r, g, bl)
        if lum < 0.09 and sat < 0.05: s.material = EPOXY
        elif r > 0.6 and bl < 0.35 and sat > 0.3: s.material = GOLD
        elif sat < 0.1 and 0.3 < lum < 0.7: s.material = TIN
        elif sat < 0.05 and lum >= 0.7: s.material = ALU
        else:
            b.inputs["Roughness"].default_value = 0.45; b.inputs["Metallic"].default_value = 0.0

# ---------- laser markings and the RF can ----------
for e in EXTRAS:
    if e["kind"] == "mark":
        # sit the decal on the package's measured top: the export lifts parts by the pad thickness
        under = [o for o in meshes if not any(k in o.data.name for k in ("_copper", "_pad", "_via", "_silk", "_soldermask", "_PCB"))]
        zt = top + e["z"]
        for o in under:
            bb = [o.matrix_world @ Vector(c) for c in o.bound_box]
            if min(v.x for v in bb) < e["x"] < max(v.x for v in bb) and min(v.y for v in bb) < -e["y"] < max(v.y for v in bb):
                zt = max(zt, max(v.z for v in bb))
        bpy.ops.mesh.primitive_plane_add(size=1, location=(e["x"], -e["y"], zt + 0.004))
        p = bpy.context.object; p.scale = (e["w"], e["h"], 1); p.rotation_euler.z = math.radians(e["a"])
        m = LASER.copy(); nt = m.node_tree; b = nt.nodes["Principled BSDF"]
        t = nt.nodes.new("ShaderNodeTexImage"); t.image = bpy.data.images.load(e["png"]); t.image.colorspace_settings.name = "Non-Color"
        nt.links.new(t.outputs["Color"], b.inputs["Alpha"]); m.blend_method = "HASHED" if hasattr(m, "blend_method") else None
        p.data.materials.append(m)
    elif e["kind"] == "can":
        w, h, t, wall = e["w"], e["h"], e["t"], 0.2
        bpy.ops.mesh.primitive_cube_add(size=1, location=kc(e["x"], e["y"], t / 2))
        can = bpy.context.object; can.scale = (w, h, t)
        bpy.ops.mesh.primitive_cube_add(size=1, location=kc(e["x"], e["y"], t / 2 - wall))
        inner = bpy.context.object; inner.scale = (w - 2 * wall, h - 2 * wall, t)
        holes = []
        for i in range(9):
            for j in range(5):
                x = e["x"] - w / 2 + 1.6 + i * (w - 3.2) / 8; y = e["y"] - h / 2 + 1.6 + j * (h - 3.2) / 4
                bpy.ops.mesh.primitive_cube_add(size=1, location=kc(x, y, t)); c = bpy.context.object; c.scale = (0.6, 0.6, 1); holes.append(c)
        bpy.ops.object.select_all(action="DESELECT")
        for c in holes: c.select_set(True)
        bpy.context.view_layer.objects.active = holes[0]; bpy.ops.object.join(); hj = holes[0]
        for cut in (inner, hj):
            md = can.modifiers.new("cut", "BOOLEAN"); md.object = cut; md.operation = "DIFFERENCE"
            bpy.context.view_layer.objects.active = can; bpy.ops.object.modifier_apply(modifier=md.name)
            bpy.data.objects.remove(cut)
        bv = can.modifiers.new("bevel", "BEVEL"); bv.width = 0.12; bv.segments = 2
        can.data.materials.append(bump(principled("can", (0.52, 0.52, 0.52), 1.0, 0.32), 2, 0.06))

# ---------- studio ----------
sc = bpy.context.scene
world = bpy.data.worlds.new("w"); sc.world = world; world.use_nodes = True
world.node_tree.nodes["Background"].inputs["Color"].default_value = (0.004, 0.0045, 0.006, 1)
world.node_tree.nodes["Background"].inputs["Strength"].default_value = 1.0

sc.render.film_transparent = True  # the studio backdrop is composited in cycles.py

T = kc(*V["target"]); az, el = math.radians(V["az"]), math.radians(V["el"])
cam_pos = T + V["dist"] * Vector((math.cos(el) * math.cos(az), math.cos(el) * math.sin(az), math.sin(el)))
bpy.ops.object.camera_add(location=cam_pos)
cam = bpy.context.object; sc.camera = cam
cam.rotation_euler = (T - cam_pos).to_track_quat("-Z", "Y").to_euler()
cam.data.lens = V["lens"]; cam.data.sensor_width = 36; cam.data.clip_start = 1; cam.data.clip_end = 5000
cam.data.shift_x, cam.data.shift_y = V["shift"]
cam.data.dof.use_dof = True; cam.data.dof.focus_distance = (kc(*V["focus"], 1.5) - cam_pos).length
cam.data.dof.aperture_fstop = V["fstop"] / S  # the scene is in mm but Blender sizes the aperture in metres
cam.data.dof.aperture_blades = 7

def area(name, loc, power, size, color=(1, 1, 1), shape="RECTANGLE", sy=None):
    bpy.ops.object.light_add(type="AREA", location=loc)
    l = bpy.context.object; l.name = name; l.data.energy = power; l.data.color = color
    l.data.shape = shape; l.data.size = size; l.data.size_y = sy or size
    l.rotation_euler = (T - Vector(loc)).to_track_quat("-Z", "Y").to_euler()
    return l

c = kc(50, 31)
# soft key from camera-left and above, big softbox
area("key", c + Vector((-140, -60, 170)), 4.5e4, 160, (1.0, 0.96, 0.9), sy=110)
# rim from behind, a long strip, cool, picks out package edges and the gloss
area("rim", c + Vector((60, 210, 22)), 5.0e4, 260, (0.78, 0.86, 1.0), sy=40)
# warm kicker from the right to give the copper something to reflect
area("kick", c + Vector((190, -10, 50)), 1.5e4, 80, V.get("kick", (1.0, 0.72, 0.45)), sy=160)
# faint fill near camera
area("fill", cam_pos + Vector((0, 0, 40)), 3.0e3, 120)

sc.render.engine = "CYCLES"
cy = sc.cycles; cy.samples = SAMPLES; cy.use_denoising = True; cy.denoiser = "OPENIMAGEDENOISE"
cy.max_bounces = 8; cy.transparent_max_bounces = 16; cy.caustics_reflective = False; cy.caustics_refractive = False
try:
    prefs = bpy.context.preferences.addons["cycles"].preferences; prefs.compute_device_type = "METAL"; prefs.get_devices()
    for d in prefs.devices: d.use = True
    cy.device = "GPU"
except Exception as ex: print("GPU unavailable:", ex)
sc.render.resolution_x, sc.render.resolution_y = W, H; sc.render.resolution_percentage = 100
sc.view_settings.view_transform = "AgX"; sc.view_settings.look = "AgX - Medium High Contrast"
sc.view_settings.exposure = V.get("exposure", 2.0)
sc.render.image_settings.file_format = "PNG"; sc.render.image_settings.color_mode = "RGBA"; sc.render.image_settings.color_depth = "16"
sc.render.filepath = OUT
bpy.ops.render.render(write_still=True)
print("WROTE", OUT)

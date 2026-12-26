"""Production placements for the photographic assets. Shared by the generators."""
# (width, vertical offset, forward offset, curvature, inertia)
mounts = {
    "dog/ears": (1.58, .12, -.16, .12, .78),
    "dog/snout": (.54, .036, .035, .19, 0),
    "puppy/ears": (1.68, .155, -.19, .10, 1),
    "puppy/nose": (.34, .012, .04, .16, 0),
    "cat/ears": (1.27, -.085, -.13, .10, .1),
    "cat/whiskers": (1.21, .08, .03, .12, 0),
    "bunny/ears": (.95, -.21, -.14, .09, .2),
    "bunny/nose": (.44, .078, .02, .12, 0),
    "flowers/flowers": (1.42, .19, .02, .2, .15),
    "king/crown": (1.19, -.23, .02, .16, 0),
    "sunglasses/glasses": (1.18, .052, .07, .17, 0),
    "gentleman/mustache": (.64, .014, .04, .15, .35),
    "gentleman/hat": (1.19, -.30, 0, .15, 0),
    "clown/nose": (.29, 0, .06, .12, 0),
    "devil/horns": (1.08, -.12, -.07, .12, 0),
    "slime/slime": (1.27, .26, -.01, .18, .95),
}
# Body width, centre, vertical location of the eyes, eye spacing, feature scale
bodies = {
    "potato": (1.14, .02, -.14, .18, 1.21),
    "banana": (1.36, .02, -.38, .126, .81),
    "pickle": (1.42, -.05, -.11, .165, 1),
    "jellyfish": (1.54, .30, -.55, .153, .80),
    "icecream": (1.4, .04, -.48, .19, 1.1),
    "broccoli": (1.8, -.02, -.29, .215, 1.2),
    "peanut": (1.02, .03, -.27, .14, .86),
}
scenes = {"potato":0,"banana":1,"pickle":2,"jellyfish":3,"icecream":5,"broccoli":1,
          "peanut":4,"popcat":8,"alien":7}
rooms = {"night-city/city":6,"space/space":7,"studio/studio":8}
masks = {"tiger/paint":(1.26,.065), "skull/paint":(1.09,.145),
         "disguise/disguise":(1.08,.12), "hero/mask":(1.01,.01)}
packed = set(masks) | set(mounts) | set(rooms) | {f"{k}/scene" for k in scenes} | {f"{k}/{k}" for k in bodies}
packed.update(["funny-potato/scene","popcat/popcat","dog/tongue","puppy/tongue","hearts/heart","tongue-tied/tongue"])


def original(path):
    return path.removeprefix("effects/").removesuffix(".webp") not in packed


def place(effects):
    for name,(size,y) in masks.items():
        key,file = name.split("/")
        effects[key]["layers"][0] = dict(type="sprite", at=[33,263], texture=file+".webp",
                                         width=size, offset=[0,y,.05], curve=.17)
    for name, (width, y, z, curve, flex) in mounts.items():
        key, file = name.split("/")
        layer = next(l for l in effects[key]["layers"] if l.get("texture") == file+".webp")
        at = layer["at"]
        layer.clear()
        layer.update(type="sprite", texture=file+".webp", at=at, width=width, offset=[0,y,z], curve=curve, flex=flex)
    for key,(width,y,eyes,gap,scale) in bodies.items():
        _, body, features = effects[key]["layers"]
        features.update(melt=.57, feather=.42)
        body.clear()
        body.update(type="sprite", texture=key+".webp", at=[234,454], width=width,
                    offset=[0,y,0], billboard=True, flex=.98 if key=="jellyfish" else .34)
        for p,x,dy in zip(features["parts"], [0,-gap,gap], [(.17 if key=='jellyfish' else .24)*scale,0,0]):
            p.update(scale=scale, shift=[x,round(eyes+dy,3)], depth=.15)
    cat = effects["popcat"]["layers"][1]
    cat.update(width=1.75,offset=[0,.01,0],frames=4,columns=2,billboard=False,curve=.12)
    effects["popcat"]["name"]["tr"] = "Patlayan Kedi"
    effects["dog"]["layers"][-1].update(width=.84,offset=[0,0,.05],flex=.53)
    effects["puppy"]["layers"][-1].update(width=.51,offset=[0,.24,.05],flex=.87)
    for l in effects["hearts"]["layers"][-2:]:
        l.update(width=.52)


"""Pack original RGBA production sheets into runtime textures.
Run make_art.py --json first. Arguments: dog.png props.png foods.png animals.png rooms.png masks.png.
The checked-in WebPs are final assets. The source sheets are not part of the repository.
"""
import sys
from tempfile import NamedTemporaryFile
from pathlib import Path
from math import sin, pi
from PIL import Image, ImageOps, ImageFilter
from render3d import HARVEST
from portraits import scenes, rooms, bodies, masks

root = Path(__file__).resolve().parents[1] / "assets/effects"


def save(name, im):
    path = root / (name+".webp")
    with NamedTemporaryFile(dir=path.parent, delete=False) as stream:
        tmp = Path(stream.name)
    try:
        im.save(tmp, format="WEBP", quality=93, method=5)
        tmp.replace(path)
    finally:
        tmp.unlink(missing_ok=True)


def split(path, count):
    sheet = Image.open(path)
    w,h = sheet.width/count, sheet.height/count
    for i in range(count**2):
        x,y = i%count*w,i//count*h
        im = sheet.crop((round(x),round(y),round(x+w),round(y+h)))
        if im.mode=="RGBA":
            # The source atlas includes a few wisps from neighbouring cells.
            if path == sys.argv[1] and i == 2:
                im = im.crop((0,0,505,im.height))
            box = im.getchannel("A").point(lambda a: 255 if a>100 else 0).getbbox()
            yield im.crop(box)
        else:
            yield im.crop((4,4,im.width-4,im.height-4))


dog, props, foods, animals, back, faces = [list(split(path,n)) for path,n in zip(sys.argv[1:], [2,3,3,3,3,2], strict=True)]


def tile(im,w,h):
    return ImageOps.pad(im,(w,h),method=Image.Resampling.LANCZOS)


def pair(im,w,h):
    out = Image.new("RGBA",(512,h))
    part = im.resize((w,h),Image.Resampling.LANCZOS)
    out.alpha_composite(part)
    out.alpha_composite(ImageOps.mirror(part),(512-w,0))
    return out


def shadow(im):
    out = Image.new("RGBA",(im.width+32,im.height+32))
    shade = Image.new("RGBA",im.size,(36,11,6))
    shade.putalpha(im.getchannel("A").point(lambda a:a*.52))
    out.alpha_composite(shade,(16,25))
    out = out.filter(ImageFilter.GaussianBlur(7))
    out.alpha_composite(im,(16,13))
    return out


for name, im in {
    "dog/ears":pair(dog[0],151,231), "dog/snout":dog[1],
    "cat/ears":pair(ImageOps.mirror(dog[3]),165,174), "cat/whiskers":animals[2],
    "puppy/ears":pair(animals[3].crop((0,0,animals[3].width//2,animals[3].height)),142,235), "puppy/nose":animals[4],
    "bunny/ears":pair(ImageOps.mirror(props[5]),137,384), "bunny/nose":animals[8],
    "flowers/flowers":props[0], "king/crown":props[1], "sunglasses/glasses":props[2],
    "devil/horns":pair(ImageOps.mirror(props[4]),122,173),
    "gentleman/mustache":props[6], "gentleman/hat":props[7],
    "slime/slime":animals[6], "clown/nose":animals[5]
}.items():
    save(name,shadow(im))

for name,im in zip(masks,faces,strict=True):
    save(name,shadow(im))

for name,i in {**rooms, **{key+"/scene":n for key,n in scenes.items()}}.items():
    save(name,back[i].filter(ImageFilter.GaussianBlur(1.25)))
for name,i in zip(bodies,[0,1,2,3,5,7,6],strict=True):
    save(name+"/"+name,foods[i])


pile = back[0].resize((1280,720)).convert("RGBA")
for x,y,w,h,angle in HARVEST:
    potato = foods[0].resize((w*2,h*2)).rotate(-angle, Image.Resampling.BICUBIC, expand=True)
    pile.alpha_composite(shadow(potato), (x-potato.width//2-16,y-potato.height//2-16))
save("funny-potato/scene",pile)

def sequence(name,cols,frames):
    w,h = frames[0].size
    out = Image.new("RGBA",(cols*w,h*(len(frames)//cols)))
    for j,f in enumerate(frames):
        out.alpha_composite(f,(j%cols*w,j//cols*h))
    save(name,out)


sequence("popcat/popcat",2,[tile(animals[i],400,400) for i in (0,0,1,1)])
beats = []
for i in range(12):
    size = round(172 + 21*sin(i*pi/12)**4)
    f = Image.new("RGBA",(200,200))
    f.alpha_composite(tile(props[3],size,size),((200-size)//2,)*2)
    beats.append(f)
sequence("hearts/heart",6,beats)

# The tongue grows towards the lens and recoils, with a shorter looping pant for puppy.
for name in ["dog","puppy","tongue-tied"]:
    lick = name=="dog"
    frames = []
    for i in range(30 if lick else 12):
        t = i/29 if lick else i/12
        phase = min(1,t*4,(1-t)*4) if lick else 1
        reach = sin(phase*pi/2)
        w = int((128+45*sin(pi*t) if lick else 139)*reach)+1
        h = int((235+42*sin(3*pi*t) if lick else 246+24*sin(2*pi*t))*reach)+1
        f = Image.new("RGBA",(300,600 if lick else 330))
        tip = dog[2].resize((w,h),Image.Resampling.LANCZOS)
        # Feather the root into the open mouth, then roll the tip up the glass.
        for row in range(min(32,h)):
            band = tip.crop((0,row,w,row+1))
            alpha = band.getchannel("A")
            for col in range(w):
                rim = 22 * (2*col/w-1)**2
                alpha.putpixel((col,0),round(alpha.getpixel((col,0))*min(1,max(0,(row-rim)/10))))
            band.putalpha(alpha)
            tip.paste(band,(0,row))
        x = (300-w)//2+round(9*sin(2*pi*t))
        if lick:
            curl = min(1,max(0,(t-.39)*4))
            rise = round(curl*(h-25))
            # Interpolate premultiplied colours once. Two translucent layers
            # would let the face show through halfway through the roll.
            if curl:
                tip = Image.blend(tip.convert("RGBa"), ImageOps.flip(tip).convert("RGBa"), curl).convert("RGBA")
            f.alpha_composite(tip,(x,267-rise))
        else:
            f.alpha_composite(tip,(x,35))
        frames.append(f)
    sequence(name+"/tongue",6,frames)

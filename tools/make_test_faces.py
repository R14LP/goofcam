"""Pack three original transparent 3x2 portrait sheets and run the independent
MediaPipe reference. Usage: python tools/make_test_faces.py face.task a.png b.png c.png
Use the float16/1 Face Landmarker task from storage.googleapis.com/mediapipe-models.
"""
import sys
from pathlib import Path
from PIL import Image
import mediapipe as mp

data = Path(__file__).resolve().parents[1] / "app/tests/data"
vision = mp.tasks.vision
options = vision.FaceLandmarkerOptions(min_face_detection_confidence=0.2, base_options=mp.tasks.BaseOptions(model_asset_path=sys.argv[1]))
with vision.FaceLandmarker.create_from_options(options) as detector:
    def detect(im):
        import numpy as np
        result = detector.detect(mp.Image(image_format=mp.ImageFormat.SRGB, data=np.asarray(im.convert("RGB"))))
        return result.face_landmarks[0]

    for pair, path in enumerate(sys.argv[2:]):
        sheet = Image.open(path).convert("RGBA")
        for row in range(2):
            n = pair * 2 + row
            for col, pose in enumerate(("neutral", "smile", "open")):
                x, y = col * 512, row * 512
                cell = sheet.crop((x, y, x+512, y+512))
                points = detect(cell)
                size = round(263 / (points[454].x - points[234].x))
                left = round(640 - size * points[1].x)
                top = round(349 - size * points[168].y)
                # Extend the shirt below the portrait to the edge of the frame.
                size = max(size, 720 - top)
                im = Image.new("RGBA", (1280, 720))
                im.alpha_composite(cell.resize((size,size),Image.Resampling.LANCZOS), (left,top))
                im.save(data / f"people/{n}_{pose}.webp", quality=94)
                print(n,pose,left,top,size)
    for pose in ("neutral","open","smile","far"):
        room = Image.new("RGB", (1280,720), (159,181,193))
        person = Image.open(data / f"people/0_{'neutral' if pose=='far' else pose}.webp")
        if pose == "far":
            person = person.resize((640,360))
        room.paste(person,(620,360) if pose=="far" else (0,0),person)
        room.save(data / f"{pose}.png")
        (data / f"{pose}_landmarks.txt").write_text("".join(f"{p.x:.8f} {p.y:.8f} {p.z:.8f}\n" for p in detect(room)),newline="\n")

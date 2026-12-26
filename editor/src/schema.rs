//! Every layer type and its settings, as the editor shows them.
//!
//! The effect format itself lives in `goofcam::effect`; a test checks that both agree.

use serde_json::{Value, json};

/// English and Turkish.
pub type Text = (&'static str, &'static str);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// Slider: smallest and largest suggested value. Typing may go beyond, up to the hard limits.
    Number(f64, f64),
    Whole(u32, u32),
    Flag,
    Color,
    Image,
    Choice(&'static [(&'static str, Text)]),
    /// One face point, or the middle of several.
    Anchor,
    /// Named numbers side by side, with the suggested reach.
    Numbers(&'static [Text], f64, f64),
    /// The same, but not used at all until switched on, with these numbers (JSON) to begin with.
    Optional(&'static [Text], f64, f64, &'static str),
    /// Two face points whose distance is added.
    Stretch,
    Trigger,
    Follow,
    /// A list of things with settings of their own.
    List(&'static [Field], Text),
}

#[derive(Debug, PartialEq)]
pub struct Field {
    pub key: &'static str,
    pub name: Text,
    pub help: Text,
    pub kind: Kind,
    /// What the program uses when the field is missing, as JSON. Empty: the field is required.
    pub default: &'static str,
    /// Shown under "More".
    pub extra: bool,
}

pub struct LayerKind {
    pub id: &'static str,
    pub name: Text,
    pub help: Text,
    pub fields: &'static [Field],
    /// What a new layer starts with, as JSON.
    pub start: &'static str,
}

const fn f(key: &'static str, name: Text, help: Text, kind: Kind, default: &'static str) -> Field {
    Field { key, name, help, kind, default, extra: false }
}
const fn more(key: &'static str, name: Text, help: Text, kind: Kind, default: &'static str) -> Field {
    Field { key, name, help, kind, default, extra: true }
}

const NONE: Text = ("", "");
const BLEND: Kind = Kind::Choice(&[("normal", ("Normal", "Normal")), ("multiply", ("Multiply (makeup)", "Çarp (makyaj)")), ("add", ("Add (light)", "Ekle (ışık)"))]);
const LOOK: Kind = Kind::Choice(&[("cartoon", ("Cartoon", "Çizgi film")), ("neon", ("Neon", "Neon")), ("glitch", ("Glitch", "Bozuk yayın"))]);
const RIGHT_DOWN: &[Text] = &[("right", "sağ"), ("down", "aşağı")];
const WIDTH_HEIGHT: &[Text] = &[("width", "en"), ("height", "boy")];
const IMAGE: Field = f("texture", ("Picture", "Resim"), ("PNG or WebP with a transparent background works best", "Arka planı saydam PNG veya WebP en iyisidir"), Kind::Image, "");
const OPACITY: Field = f("opacity", ("Opacity", "Opaklık"), NONE, Kind::Number(0.0, 1.0), "1");
const BLENDING: Field = f("blend", ("Blending", "Karıştırma"), ("Multiply darkens like makeup, Add brightens like light", "Çarp makyaj gibi koyultur, Ekle ışık gibi parlatır"), BLEND, "\"normal\"");
const TRIGGER: Field = f("trigger", ("Show on an expression", "Mimikle göster"), ("The layer appears only while the expression is strong enough", "Katman yalnızca mimik yeterince güçlüyken görünür"), Kind::Trigger, "null");
const AT: Field = f("at", ("Place on the face", "Yüzdeki yeri"), ("The face point it sticks to", "Yapıştığı yüz noktası"), Kind::Anchor, "");
const STRETCH: Field = more("stretch", ("Grow with", "Şununla uza"), ("Adds the distance between two face points to the height, so an open mouth still fits", "İki yüz noktasının arasını boya ekler, böylece açılan ağız kesilmez"), Kind::Stretch, "null");

const WARP_POINT: &[Field] = &[
    AT,
    f("radius", ("Radius", "Yarıçap"), ("In face widths", "Yüz genişliği cinsinden"), Kind::Number(0.05, 1.5), ""),
    f("bulge", ("Bulge", "Şişirme"), ("Above zero magnifies, below zero shrinks", "Sıfırın üstü büyütür, altı küçültür"), Kind::Number(-1.0, 1.0), "0"),
    f("shift", ("Move", "Kaydır"), NONE, Kind::Numbers(RIGHT_DOWN, -0.6, 0.6), "[0,0]"),
];
const ERASE: &[Field] = &[
    AT,
    f("size", ("Size", "Boyut"), NONE, Kind::Numbers(WIDTH_HEIGHT, 0.05, 1.5), ""),
    f("shift", ("Move", "Kaydır"), NONE, Kind::Numbers(RIGHT_DOWN, -0.6, 0.6), "[0,0]"),
    STRETCH,
];
const PART: &[Field] = &[
    f("at", ("Copy from", "Buradan kopyala"), ("Middle of the piece of the camera picture", "Kamera görüntüsünden alınan parçanın ortası"), Kind::Anchor, ""),
    f("size", ("Size", "Boyut"), NONE, Kind::Numbers(WIDTH_HEIGHT, 0.05, 1.5), ""),
    f("to", ("Draw at", "Buraya çiz"), ("Without this it stays at its old place", "Boşsa eski yerinde kalır"), Kind::Anchor, "null"),
    f("shift", ("Move", "Kaydır"), NONE, Kind::Numbers(RIGHT_DOWN, -1.0, 1.0), "[0,0]"),
    f("scale", ("Scale", "Büyütme"), NONE, Kind::Number(0.2, 4.0), "1"),
    f("turn", ("Turn", "Döndür"), ("Degrees, clockwise", "Derece, saat yönünde"), Kind::Number(-180.0, 180.0), "0"),
    more("depth", ("Depth", "Öne uzaklık"), ("How far in front of the face it floats, so it stays on the surface of an object when the head turns", "Yüzden ne kadar önde durduğu; kafa dönünce nesnenin yüzeyinde kalması için"), Kind::Number(-0.5, 1.0), "0"),
    STRETCH,
    more("lipMask", ("Follow the lips", "Dudağı izle"), ("Cuts the piece along the lips, so no cheek comes along. Needs \"Copy from\" and \"Grow with\" at the outer lips (0 and 17)", "Parçayı dudak çizgisinden keser, yanak taşmaz. \"Buradan kopyala\" ve \"Şununla uza\" dudakların dışı (0 ve 17) olmalı"), Kind::Flag, "false"),
    more("screen", ("Fixed on the screen", "Ekranda sabit"), ("Stays at a place on the screen instead of the face. Not together with \"Draw at\" or depth", "Yüz yerine ekranda bir yerde durur. \"Buraya çiz\" ve öne uzaklıkla birlikte olmaz"), Kind::Optional(&[("across", "yatay"), ("down", "dikey"), ("size", "boyut")], 0.0, 1.0, "[0.5,0.5,0.4]"), "null"),
];

pub const LAYERS: &[LayerKind] = &[
    LayerKind {
        id: "sprite",
        name: ("Picture on the head", "Kafaya bağlı resim"),
        help: ("Hats, ears, glasses, a tongue. Can be animated or turn with the head", "Şapka, kulak, gözlük, dil. Animasyonlu olabilir veya kafayla dönebilir"),
        fields: &[
            IMAGE,
            AT,
            f("width", ("Width", "Genişlik"), ("In face widths; the height follows from the picture", "Yüz genişliği cinsinden; boyu resimden gelir"), Kind::Number(0.05, 4.0), ""),
            f("offset", ("Move", "Kaydır"), ("Right, down, and towards the camera, in face widths", "Sağa, aşağı ve kameraya doğru, yüz genişliği cinsinden"), Kind::Numbers(&[("right", "sağ"), ("down", "aşağı"), ("front", "öne")], -2.0, 2.0), "[0,0,0]"),
            OPACITY,
            BLENDING,
            f("flip", ("Mirror the picture", "Resmi aynala"), NONE, Kind::Flag, "false"),
            f("sway", ("Swing", "Sallanma"), ("Degrees", "Derece"), Kind::Number(0.0, 45.0), "0"),
            TRIGGER,
            more("frames", ("Animation frames", "Animasyon karesi"), ("How many frames the picture holds, left to right, row by row", "Resimdeki kare sayısı, soldan sağa ve satır satır"), Kind::Whole(1, 256), "1"),
            more("columns", ("Frames per row", "Satırdaki kare"), ("Empty: all in one row", "Boşsa hepsi tek satırda"), Kind::Whole(1, 256), "null"),
            more("fps", ("Frames per second", "Saniyedeki kare"), NONE, Kind::Number(1.0, 60.0), "15"),
            more("follow", ("Choose the frame by", "Kareyi şu seçsin"), ("An expression or the turn of the head picks the frame instead of time", "Kareyi zaman yerine bir mimik veya kafanın dönüşü seçer"), Kind::Follow, "null"),
            more("alternate", ("Second pose on", "İkinci poz"), ("The picture holds every head angle twice: first the normal pose, then the one for this expression", "Resimde her kafa açısı iki kez bulunur: önce normal poz, sonra bu mimiğin pozu"), Kind::Trigger, "null"),
            more("once", ("Play once", "Bir kez oynat"), ("Finishes even when the expression ends. Needs \"Show on an expression\"", "Mimik bitse de sonuna kadar oynar. \"Mimikle göster\" gerekir"), Kind::Flag, "false"),
            more("pinAt", ("Stick to the glass from frame", "Şu kareden sonra ekrana yapış"), ("For traces that stay on the screen, like a lick. Needs \"Play once\"", "Yalama izi gibi ekranda kalan izler için. \"Bir kez oynat\" gerekir"), Kind::Whole(0, 255), "null"),
            more("curve", ("Curvature", "Eğrilik"), ("Recess the sides as a fraction of width", "Kenarları genişliğin bu oranında geriye alır"), Kind::Number(0.0, 0.25), "0"),
            more("flex", ("Loose lower end", "Gevşek alt uç"), ("The lower part lags behind quick movements", "Alt kısım hızlı hareketleri geriden izler"), Kind::Number(0.0, 1.0), "0"),
            more("billboard", ("Always face the viewer", "Hep izleyiciye dönük"), ("For pictures that already show the turn", "Dönüşü zaten gösteren resimler için"), Kind::Flag, "false"),
        ],
        start: r#"{"type":"sprite","texture":"","at":10,"width":1.2,"offset":[0,-0.3,0]}"#,
    },
    LayerKind {
        id: "faceTexture",
        name: ("Face paint", "Yüz boyası"),
        help: ("Makeup or paint wrapped onto the face. You can paint right here with the brush", "Yüze sarılan makyaj veya boya. Fırçayla doğrudan burada boyayabilirsin"),
        fields: &[IMAGE, OPACITY, BLENDING, f("tint", ("Tint", "Renk tonu"), ("The picture's colours are multiplied by this", "Resmin renkleri bununla çarpılır"), Kind::Color, "[1,1,1]"), TRIGGER],
        start: r#"{"type":"faceTexture","texture":""}"#,
    },
    LayerKind {
        id: "warp",
        name: ("Bend the face", "Yüzü bük"),
        help: ("Makes parts bigger, smaller, or moves them", "Bölgeleri büyütür, küçültür veya kaydırır"),
        fields: &[f("points", ("Points", "Noktalar"), ("At most 19 for two faces together", "İki yüz için toplam en fazla 19"), Kind::List(WARP_POINT, ("point", "nokta")), "")],
        start: r#"{"type":"warp","points":[{"at":4,"radius":0.4,"bulge":0.4}]}"#,
    },
    LayerKind {
        id: "faceParts",
        name: ("Move face parts", "Yüz parçalarını taşı"),
        help: ("Erase, enlarge or move eyes, nose and mouth, also onto an object", "Göz, burun ve ağzı sil, büyüt, taşı veya bir nesnenin üstüne koy"),
        fields: &[
            f("erase", ("Cover with skin", "Tenle kapat"), ("Ovals painted over with skin colour", "Ten rengiyle kapatılan ovaller"), Kind::List(ERASE, ("oval", "oval")), "[]"),
            f("parts", ("Copied parts", "Kopyalanan parçalar"), ("Pieces of the camera picture drawn somewhere else", "Kamera görüntüsünden alınıp başka yere çizilen parçalar"), Kind::List(PART, ("part", "parça")), "[]"),
            f("feather", ("Soft edge", "Yumuşak kenar"), NONE, Kind::Number(0.0, 1.0), "0.35"),
            f("melt", ("Melt the skin", "Teni erit"), ("The skin around eyes and mouth disappears, so they sit on whatever is behind", "Göz ve ağzın çevresindeki ten kaybolur, alttaki nesneye otururlar"), Kind::Number(0.0, 1.0), "0"),
        ],
        start: r#"{"type":"faceParts","parts":[{"at":[13,14],"size":[0.55,0.2],"stretch":[13,14],"scale":1.6}]}"#,
    },
    LayerKind {
        id: "retouch",
        name: ("Smooth skin", "Cildi yumuşat"),
        help: NONE,
        fields: &[f("amount", ("Amount", "Miktar"), NONE, Kind::Number(0.0, 1.0), ""), f("brighten", ("Brighten", "Aydınlat"), NONE, Kind::Number(0.0, 0.5), "0")],
        start: r#"{"type":"retouch","amount":0.5}"#,
    },
    LayerKind {
        id: "iris",
        name: ("Eye colour", "Göz rengi"),
        help: NONE,
        fields: &[f("color", ("Colour", "Renk"), NONE, Kind::Color, ""), OPACITY],
        start: r#"{"type":"iris","color":[0.2,0.5,0.9],"opacity":0.7}"#,
    },
    LayerKind {
        id: "background",
        name: ("Background", "Arka plan"),
        help: ("Changes everything behind the person. Fill in one of the three", "Kişinin arkasını değiştirir. Üçünden birini doldur"),
        fields: &[
            f("blur", ("Blur", "Bulanıklık"), NONE, Kind::Number(0.0, 30.0), "0"),
            f("image", ("Picture", "Resim"), ("Fills the whole screen, best at 1280x720", "Ekranı kaplar, en iyisi 1280x720"), Kind::Image, "null"),
            f("color", ("Colour", "Renk"), NONE, Kind::Color, "null"),
        ],
        start: r#"{"type":"background","blur":10}"#,
    },
    LayerKind {
        id: "color",
        name: ("Colour mood", "Renk havası"),
        help: ("Changes the colours of the whole picture", "Bütün görüntünün renklerini değiştirir"),
        fields: &[
            f("saturation", ("Saturation", "Doygunluk"), ("0 is black and white", "0 siyah beyaz"), Kind::Number(0.0, 2.0), "1"),
            f("contrast", ("Contrast", "Kontrast"), NONE, Kind::Number(0.5, 2.0), "1"),
            f("brightness", ("Brightness", "Parlaklık"), NONE, Kind::Number(-0.5, 0.5), "0"),
            f("hue", ("Turn the colours", "Renkleri döndür"), ("Degrees", "Derece"), Kind::Number(-180.0, 180.0), "0"),
            f("vignette", ("Dark corners", "Koyu köşeler"), NONE, Kind::Number(0.0, 1.0), "0"),
            f("grain", ("Film grain", "Film greni"), NONE, Kind::Number(0.0, 0.5), "0"),
            f("posterize", ("Few colours", "Az renk"), ("Number of steps; 0 is off", "Basamak sayısı; 0 kapalı"), Kind::Number(0.0, 12.0), "0"),
            f("tint", ("Tint", "Renk tonu"), NONE, Kind::Color, "[0,0,0]"),
            f("tintAmount", ("Tint amount", "Ton miktarı"), NONE, Kind::Number(0.0, 1.0), "0"),
            more("shadows", ("Colour of dark parts", "Koyu yerlerin rengi"), NONE, Kind::Color, "[0,0,0]"),
            more("shadowsAmount", ("Amount", "Miktar"), NONE, Kind::Number(0.0, 1.0), "0"),
            more("highlights", ("Colour of bright parts", "Açık yerlerin rengi"), NONE, Kind::Color, "[0,0,0]"),
            more("highlightsAmount", ("Amount", "Miktar"), NONE, Kind::Number(0.0, 1.0), "0"),
        ],
        start: r#"{"type":"color","saturation":1.3,"contrast":1.1}"#,
    },
    LayerKind {
        id: "mosh",
        name: ("Datamosh", "Datamosh"),
        help: ("Use once per effect with a moving camera image.", "Hareketli görüntüde efekt başına bir kez kullan."),
        fields: &[
            f("mode", ("Starting mode", "Başlangıç modu"), NONE, Kind::Choice(&[("stretch", ("Stretch", "Uzat")), ("glide", ("Glide", "Kaydır")), ("break", ("Break", "Dondur"))]), ""),
            f("repeats", ("Stretch repeats", "Uzatma tekrarı"), NONE, Kind::Whole(1, 4), "4"),
            f("opacity", ("Live opacity in Break", "Dondururken canlı görüntü opaklığı"), NONE, Kind::Number(0.0, 1.0), "0.5"),
        ],
        start: r#"{"type":"mosh","mode":"stretch"}"#,
    },
    LayerKind {
        id: "style",
        name: ("Whole-picture style", "Görüntü stili"),
        help: NONE,
        fields: &[f("look", ("Style", "Stil"), NONE, LOOK, "")],
        start: r#"{"type":"style","look":"cartoon"}"#,
    },
    LayerKind {
        id: "overlay",
        name: ("Picture over the screen", "Ekranı kaplayan resim"),
        help: ("A frame, or a scene for an object with your face", "Çerçeve veya yüzünün konacağı nesnenin sahnesi"),
        fields: &[IMAGE, OPACITY, BLENDING],
        start: r#"{"type":"overlay","texture":""}"#,
    },
    LayerKind {
        id: "faceSwap",
        name: ("Swap two faces", "İki yüzü değiştir"),
        help: ("Needs two people in the picture", "Görüntüde iki kişi gerekir"),
        fields: &[],
        start: r#"{"type":"faceSwap"}"#,
    },
];

pub fn kind(layer: &Value) -> Option<&'static LayerKind> {
    let id = layer.get("type")?.as_str()?;
    LAYERS.iter().find(|l| l.id == id)
}

impl Field {
    pub fn required(&self) -> bool {
        self.default.is_empty()
    }

    pub fn default_value(&self) -> Value {
        serde_json::from_str(self.default).unwrap_or(Value::Null)
    }
}

/// A new thing for a `Kind::List`.
pub fn new_item(fields: &[Field]) -> Value {
    if fields.iter().any(|f| f.key == "radius") {
        json!({"at": 4, "radius": 0.3, "bulge": 0.3})
    } else if fields.iter().any(|f| f.key == "scale") {
        json!({"at": [33, 133], "size": [0.35, 0.22], "scale": 1.5})
    } else {
        json!({"at": 4, "size": [0.4, 0.35]})
    }
}

/// Handy places on the face. Left and right are as seen in the picture.
pub const PLACES: &[(&str, Text)] = &[
    ("10", ("Top of the forehead", "Alnın üstü")),
    ("151", ("Forehead", "Alın")),
    ("168", ("Between the brows", "Kaşların arası")),
    ("4", ("Tip of the nose", "Burun ucu")),
    ("164", ("Under the nose", "Burnun altı")),
    ("[13,14]", ("Mouth", "Ağız")),
    ("[0,17]", ("Lips, outer edge", "Dudakların dışı")),
    ("152", ("Chin", "Çene ucu")),
    ("[33,133]", ("Left eye", "Soldaki göz")),
    ("[263,362]", ("Right eye", "Sağdaki göz")),
    ("105", ("Left brow", "Soldaki kaş")),
    ("334", ("Right brow", "Sağdaki kaş")),
    ("50", ("Left cheek", "Soldaki yanak")),
    ("280", ("Right cheek", "Sağdaki yanak")),
    ("234", ("Left side of the face", "Yüzün solu")),
    ("454", ("Right side of the face", "Yüzün sağı")),
    ("[234,454]", ("Middle of the head", "Kafanın ortası")),
];

pub const HEAD_YAW: &str = goofcam::effect::HEAD_YAW;

/// Expressions people look for first; the rest follow under their own names.
pub const EXPRESSIONS: &[(&str, Text)] = &[
    ("jawOpen", ("Mouth open", "Ağız açık")),
    ("mouthSmileLeft", ("Smile", "Gülümseme")),
    ("browInnerUp", ("Brows up", "Kaş kaldırma")),
    ("browDownLeft", ("Brows down", "Kaş çatma")),
    ("eyeBlinkLeft", ("Left eye closed", "Sol göz kapalı")),
    ("eyeBlinkRight", ("Right eye closed", "Sağ göz kapalı")),
    ("mouthPucker", ("Kiss", "Öpücük")),
    ("mouthFunnel", ("Mouth like an O", "O şeklinde ağız")),
    ("mouthFrownLeft", ("Sad mouth", "Üzgün ağız")),
    ("eyeWideLeft", ("Eyes wide", "Gözler kocaman")),
    ("jawLeft", ("Jaw to the left", "Çene sola")),
    ("jawRight", ("Jaw to the right", "Çene sağa")),
    ("cheekPuff", ("Cheeks puffed", "Şişik yanak")),
    ("noseSneerLeft", ("Nose wrinkled", "Burun kırıştırma")),
];

pub const CATEGORIES: &[(&str, Text)] = &[
    ("funny", ("Funny", "Eğlenceli")),
    ("characters", ("Characters", "Karakterler")),
    ("cute", ("Cute", "Sevimli")),
    ("beauty", ("Beauty", "Güzellik")),
    ("dark", ("Dark Side", "Karanlık Taraf")),
    ("color", ("Color Effect", "Renk Efektleri")),
    ("background", ("Backgrounds", "Arka Planlar")),
];

/// Starting points: id, name, what it is, and the layers. `placeholder.png` and `paint.png` are made on the spot.
pub struct Template {
    pub name: Text,
    pub help: Text,
    pub layers: &'static str,
}

pub const TEMPLATES: &[Template] = &[
    Template { name: ("Empty", "Boş"), help: ("Start from nothing", "Sıfırdan başla"), layers: "[]" },
    Template {
        name: ("Hat or ears", "Şapka veya kulak"),
        help: ("Your picture on top of the head", "Resmin kafanın üstünde"),
        layers: r#"[{"type":"sprite","texture":"placeholder.png","at":10,"width":1.1,"offset":[0,-0.35,0]}]"#,
    },
    Template {
        name: ("Glasses", "Gözlük"),
        help: ("Your picture over the eyes", "Resmin gözlerin üstünde"),
        layers: r#"[{"type":"sprite","texture":"placeholder.png","at":168,"width":0.95,"offset":[0,0.05,0.05]}]"#,
    },
    Template {
        name: ("Face paint", "Yüz boyası"),
        help: ("Paint on the face with a brush", "Fırçayla yüzü boya"),
        layers: r#"[{"type":"faceTexture","texture":"paint.png"}]"#,
    },
    Template {
        name: ("Funny face", "Komik yüz"),
        help: ("Big eyes, small nose, wide mouth", "Büyük göz, küçük burun, geniş ağız"),
        layers: r#"[{"type":"warp","points":[{"at":[33,133],"radius":0.3,"bulge":0.5},{"at":[263,362],"radius":0.3,"bulge":0.5},{"at":4,"radius":0.25,"bulge":-0.4},{"at":[13,14],"radius":0.4,"bulge":0.35}]}]"#,
    },
    Template {
        name: ("Talking object", "Konuşan nesne"),
        help: ("Your eyes and mouth on a picture", "Gözlerin ve ağzın bir resmin üstünde"),
        layers: r#"[{"type":"background","color":[0.98,0.8,0.25]},{"type":"sprite","texture":"placeholder.png","at":[234,454],"width":2.2,"offset":[0,0,0]},{"type":"faceParts","melt":0.9,"feather":0.45,"parts":[{"at":[0,17],"size":[0.52,0.15],"stretch":[0,17],"to":[234,454],"shift":[0,0.4],"scale":1.6},{"at":[33,133],"size":[0.33,0.2],"to":[234,454],"shift":[-0.36,-0.2],"scale":1.7},{"at":[263,362],"size":[0.33,0.2],"to":[234,454],"shift":[0.36,-0.2],"scale":1.7}]}]"#,
    },
    Template {
        name: ("Mouth surprise", "Ağız sürprizi"),
        help: ("Something appears when the mouth opens", "Ağız açılınca bir şey çıkar"),
        layers: r#"[{"type":"sprite","texture":"placeholder.png","at":[13,14],"width":0.6,"offset":[0,0.3,0.05],"trigger":{"expression":"jawOpen","above":0.3}}]"#,
    },
    Template {
        name: ("New background", "Yeni arka plan"),
        help: ("Something else behind you", "Arkanda başka bir yer"),
        layers: r#"[{"type":"background","color":[0.15,0.2,0.45]}]"#,
    },
    Template {
        name: ("Colour mood", "Renk havası"),
        help: ("A filter over the whole picture", "Bütün görüntüye filtre"),
        layers: r#"[{"type":"retouch","amount":0.4},{"type":"color","saturation":1.15,"contrast":1.08,"tint":[1,0.75,0.5],"tintAmount":0.15,"vignette":0.3}]"#,
    },
];

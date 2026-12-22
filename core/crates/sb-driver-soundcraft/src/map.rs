// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Soundcraft Ui keys, fader law, and the tree built from what the mixer reports.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use sb_model::{
    Danger, Group, GroupKind, ParamDef, ParamKind, ParamTree, Range, Role, Steps, ToggleLabels, Unit, Value,
};

/// Lowest fader value the model uses; "minus infinity" maps to this.
pub const MIN_DB: f64 = -90.0;
/// Highest fader value.
pub const MAX_DB: f64 = 10.0;
/// Longest channel name the mixer's own page allows.
pub const NAME_MAX_LEN: usize = 20;
/// Mute groups the driver exposes (the mixer's six user groups).
pub const MUTE_GROUPS: usize = 6;

/// The fader law: dB and level 0 to 1, copied from the table in soundcraft-ui-connection
/// (which says it matches the mixer's own page). Between points the value is interpolated.
const LAW: &[(f64, f64)] = &[
    (-100.0, 0.00126941502),
    (-99.0, 0.0014193058),
    (-98.0, 0.00158625841),
    (-97.0, 0.00177210569),
    (-96.0, 0.0019787848),
    (-95.0, 0.00220842659),
    (-94.0, 0.00246331096),
    (-93.0, 0.00274592638),
    (-92.0, 0.00305891037),
    (-91.0, 0.00340510905),
    (-90.0, 0.00378751755),
    (-89.0, 0.00420932472),
    (-88.0, 0.00467389822),
    (-87.0, 0.00518476963),
    (-86.0, 0.00574563444),
    (-85.0, 0.00636033714),
    (-84.0, 0.00703287125),
    (-83.0, 0.00776734948),
    (-82.0, 0.00856804848),
    (-81.0, 0.00943937898),
    (-80.0, 0.01038584113),
    (-79.0, 0.01141215861),
    (-78.0, 0.01252317429),
    (-77.0, 0.01372399926),
    (-76.0, 0.01501996815),
    (-75.0, 0.0164167881),
    (-74.0, 0.01792064309),
    (-73.0, 0.01953828335),
    (-72.0, 0.02127727866),
    (-71.0, 0.02314623445),
    (-70.0, 0.02515518665),
    (-69.0, 0.02731607854),
    (-68.0, 0.02964346856),
    (-67.0, 0.03215561062),
    (-66.0, 0.03487607837),
    (-65.0, 0.0378363952),
    (-64.0, 0.04108065367),
    (-63.0, 0.04467409104),
    (-62.0, 0.04872117192),
    (-61.0, 0.05341050774),
    (-60.0, 0.05882352591),
    (-59.0, 0.06435465068),
    (-58.0, 0.06995738298),
    (-57.0, 0.07563393563),
    (-56.0, 0.08138664067),
    (-55.0, 0.08721791208),
    (-54.0, 0.09313031286),
    (-53.0, 0.09912653267),
    (-52.0, 0.10520938411),
    (-51.0, 0.11138185114),
    (-50.0, 0.11764705926),
    (-49.0, 0.12400831282),
    (-48.0, 0.13046910241),
    (-47.0, 0.13703311235),
    (-46.0, 0.14370423928),
    (-45.0, 0.15048661083),
    (-44.0, 0.15738460608),
    (-43.0, 0.16440286487),
    (-42.0, 0.17154632322),
    (-41.0, 0.17882022634),
    (-40.0, 0.18623016588),
    (-39.0, 0.19378209766),
    (-38.0, 0.20148238726),
    (-37.0, 0.20933783613),
    (-36.0, 0.21735573001),
    (-35.0, 0.22554387664),
    (-34.0, 0.23391066305),
    (-33.0, 0.24246510724),
    (-32.0, 0.25121692196),
    (-31.0, 0.26017658552),
    (-30.0, 0.26935542002),
    (-29.9, 0.27028582105),
    (-29.8, 0.27121854806),
    (-29.7, 0.27215361455),
    (-29.6, 0.2730910331),
    (-29.5, 0.27403081628),
    (-29.4, 0.27497297851),
    (-29.3, 0.27591753239),
    (-29.2, 0.2768644914),
    (-29.1, 0.27781386906),
    (-29.0, 0.27876567934),
    (-28.9, 0.27971993526),
    (-28.8, 0.28067665175),
    (-28.7, 0.28163584229),
    (-28.6, 0.28259752039),
    (-28.5, 0.28356170142),
    (-28.4, 0.28452839889),
    (-28.3, 0.28549762792),
    (-28.2, 0.28646940272),
    (-28.1, 0.2874437375),
    (-28.0, 0.28842064831),
    (-27.9, 0.28940014914),
    (-27.8, 0.29038225533),
    (-27.7, 0.29136698227),
    (-27.6, 0.29235434486),
    (-27.5, 0.29334435938),
    (-27.4, 0.29433704074),
    (-27.3, 0.29533240478),
    (-27.2, 0.2963304678),
    (-27.1, 0.29733124515),
    (-27.0, 0.29833475361),
    (-26.9, 0.29934100923),
    (-26.8, 0.30035002832),
    (-26.7, 0.30136182765),
    (-26.6, 0.3023764235),
    (-26.5, 0.30339383334),
    (-26.4, 0.30441407394),
    (-26.3, 0.30543716229),
    (-26.2, 0.30646311585),
    (-26.1, 0.30749195209),
    (-26.0, 0.30852368847),
    (-25.9, 0.30955834268),
    (-25.8, 0.31059593312),
    (-25.7, 0.31163647724),
    (-25.6, 0.31267999392),
    (-25.5, 0.31372650107),
    (-25.4, 0.31477601733),
    (-25.3, 0.31582856132),
    (-25.2, 0.31688415236),
    (-25.1, 0.31794280931),
    (-25.0, 0.31900455104),
    (-24.9, 0.32006939733),
    (-24.8, 0.32113736775),
    (-24.7, 0.32220848184),
    (-24.6, 0.32328275964),
    (-24.5, 0.32436022116),
    (-24.4, 0.32544088666),
    (-24.3, 0.32652477687),
    (-24.2, 0.32761191227),
    (-24.1, 0.32870231359),
    (-24.0, 0.32979600201),
    (-23.9, 0.33089299873),
    (-23.8, 0.33199332491),
    (-23.7, 0.33309700247),
    (-23.6, 0.33420405304),
    (-23.5, 0.33531449875),
    (-23.4, 0.33642836171),
    (-23.3, 0.33754566452),
    (-23.2, 0.33866642928),
    (-23.1, 0.33979067928),
    (-23.0, 0.34091843711),
    (-22.9, 0.34204972652),
    (-22.8, 0.34318457078),
    (-22.7, 0.34432299319),
    (-22.6, 0.34546501818),
    (-22.5, 0.34661066951),
    (-22.4, 0.3477599714),
    (-22.3, 0.34891294874),
    (-22.2, 0.35006962623),
    (-22.1, 0.35123002878),
    (-22.0, 0.35239418154),
    (-21.9, 0.35356211034),
    (-21.8, 0.35473384033),
    (-21.7, 0.35590939806),
    (-21.6, 0.35708880937),
    (-21.5, 0.35827210057),
    (-21.4, 0.35945929866),
    (-21.3, 0.36065043067),
    (-21.2, 0.36184552335),
    (-21.1, 0.36304460443),
    (-21.0, 0.3642477016),
    (-20.9, 0.36545484257),
    (-20.8, 0.36666605598),
    (-20.7, 0.36788136989),
    (-20.6, 0.36910081329),
    (-20.5, 0.37032441515),
    (-20.4, 0.37155220495),
    (-20.3, 0.37278421177),
    (-20.2, 0.37402046612),
    (-20.1, 0.37526099756),
    (-20.0, 0.37650583661),
    (-19.9, 0.37775501423),
    (-19.8, 0.37900856114),
    (-19.7, 0.38026650855),
    (-19.6, 0.38152888836),
    (-19.5, 0.38279573224),
    (-19.4, 0.38406707242),
    (-19.3, 0.38534294115),
    (-19.2, 0.38662337163),
    (-19.1, 0.38790839631),
    (-19.0, 0.3891980492),
    (-18.9, 0.3904923636),
    (-18.8, 0.39179137361),
    (-18.7, 0.39309511357),
    (-18.6, 0.39440361829),
    (-18.5, 0.39571692259),
    (-18.4, 0.39703506161),
    (-18.3, 0.39835807122),
    (-18.2, 0.39968598739),
    (-18.1, 0.40101884631),
    (-18.0, 0.40235668444),
    (-17.9, 0.40369953902),
    (-17.8, 0.40504744719),
    (-17.7, 0.40640044678),
    (-17.6, 0.4077585754),
    (-17.5, 0.40912187181),
    (-17.4, 0.41049037443),
    (-17.3, 0.41186412238),
    (-17.2, 0.413243155),
    (-17.1, 0.41462751222),
    (-17.0, 0.41601723386),
    (-16.9, 0.41741236055),
    (-16.8, 0.41881293315),
    (-16.7, 0.42021899263),
    (-16.6, 0.42163058079),
    (-16.5, 0.42304773943),
    (-16.4, 0.4244705108),
    (-16.3, 0.42589893762),
    (-16.2, 0.42733306286),
    (-16.1, 0.42877293006),
    (-16.0, 0.43021858274),
    (-15.9, 0.43167006527),
    (-15.8, 0.433127422),
    (-15.7, 0.43459069787),
    (-15.6, 0.43605993828),
    (-15.5, 0.43753518863),
    (-15.4, 0.43901649513),
    (-15.3, 0.44050390413),
    (-15.2, 0.4419974623),
    (-15.1, 0.44349721679),
    (-15.0, 0.44500321534),
    (-14.9, 0.44651550555),
    (-14.8, 0.44803413586),
    (-14.7, 0.4495591548),
    (-14.6, 0.4510906114),
    (-14.5, 0.45262855513),
    (-14.4, 0.45417303545),
    (-14.3, 0.45572410279),
    (-14.2, 0.45728180732),
    (-14.1, 0.45884620002),
    (-14.0, 0.46041733201),
    (-13.9, 0.46199525474),
    (-13.8, 0.46358002012),
    (-13.7, 0.46517168032),
    (-13.6, 0.46677028784),
    (-13.5, 0.46837589552),
    (-13.4, 0.46998855658),
    (-13.3, 0.47160832456),
    (-13.2, 0.47323525313),
    (-13.1, 0.47486939642),
    (-13.0, 0.47651080892),
    (-12.9, 0.47815954522),
    (-12.8, 0.47981566039),
    (-12.7, 0.4814792095),
    (-12.6, 0.48315024807),
    (-12.5, 0.48482883186),
    (-12.4, 0.48651501676),
    (-12.3, 0.48820885899),
    (-12.2, 0.48991041491),
    (-12.1, 0.49161974108),
    (-12.0, 0.49333689432),
    (-11.9, 0.49506193132),
    (-11.8, 0.49679490936),
    (-11.7, 0.49853588548),
    (-11.6, 0.50028491695),
    (-11.5, 0.5020420613),
    (-11.4, 0.50380737579),
    (-11.3, 0.50558091793),
    (-11.2, 0.50736274524),
    (-11.1, 0.50915291533),
    (-11.0, 0.51095148548),
    (-10.9, 0.51275851321),
    (-10.8, 0.51457405591),
    (-10.7, 0.51639817073),
    (-10.6, 0.51823091484),
    (-10.5, 0.52007234516),
    (-10.4, 0.52192251827),
    (-10.3, 0.52378149075),
    (-10.2, 0.52564931882),
    (-10.1, 0.52752605826),
    (-10.0, 0.5294117647),
    (-9.9, 0.53130649327),
    (-9.8, 0.53321029863),
    (-9.7, 0.53512323508),
    (-9.6, 0.53704535618),
    (-9.5, 0.53897671518),
    (-9.4, 0.54091736441),
    (-9.3, 0.54286735586),
    (-9.2, 0.54482674052),
    (-9.1, 0.54679556866),
    (-9.0, 0.54877388978),
    (-8.9, 0.5507617523),
    (-8.8, 0.55275920394),
    (-8.7, 0.55476629105),
    (-8.6, 0.55678305926),
    (-8.5, 0.55880955269),
    (-8.4, 0.56084581441),
    (-8.3, 0.5628918861),
    (-8.2, 0.56494780804),
    (-8.1, 0.56701361912),
    (-8.0, 0.56908935658),
    (-7.9, 0.57117505604),
    (-7.8, 0.57327075163),
    (-7.7, 0.57537647523),
    (-7.6, 0.57749225723),
    (-7.5, 0.5796181258),
    (-7.4, 0.58175410703),
    (-7.3, 0.58390022506),
    (-7.2, 0.58605650149),
    (-7.1, 0.58822295559),
    (-7.0, 0.59039960429),
    (-6.9, 0.59258646169),
    (-6.8, 0.59478353942),
    (-6.7, 0.59699084621),
    (-6.6, 0.59920838778),
    (-6.5, 0.60143616702),
    (-6.4, 0.60367418348),
    (-6.3, 0.60592243349),
    (-6.2, 0.60818091012),
    (-6.1, 0.61044960283),
    (-6.0, 0.61272849748),
    (-5.9, 0.6150175762),
    (-5.8, 0.61731681728),
    (-5.7, 0.61962619505),
    (-5.6, 0.62194567965),
    (-5.5, 0.62427523721),
    (-5.4, 0.62661482923),
    (-5.3, 0.62896441302),
    (-5.2, 0.63132394117),
    (-5.1, 0.63369336171),
    (-5.0, 0.63607261766),
    (-4.9, 0.63846164738),
    (-4.8, 0.64086038404),
    (-4.7, 0.64326875575),
    (-4.6, 0.6456866854),
    (-4.5, 0.64811409055),
    (-4.4, 0.65055088326),
    (-4.3, 0.65299697022),
    (-4.2, 0.65545225237),
    (-4.1, 0.6579166252),
    (-4.0, 0.66038997821),
    (-3.9, 0.6628721953),
    (-3.8, 0.66536315437),
    (-3.7, 0.66786272742),
    (-3.6, 0.67037078051),
    (-3.5, 0.67288717377),
    (-3.4, 0.67541176116),
    (-3.3, 0.67794439074),
    (-3.2, 0.68048490444),
    (-3.1, 0.68303313828),
    (-3.0, 0.685588922),
    (-2.9, 0.68815207965),
    (-2.8, 0.69072242902),
    (-2.7, 0.69329978223),
    (-2.6, 0.69588394539),
    (-2.5, 0.69847471884),
    (-2.4, 0.70107189735),
    (-2.3, 0.70367526991),
    (-2.2, 0.70628462004),
    (-2.1, 0.7088997261),
    (-2.0, 0.7115203609),
    (-1.9, 0.71414629236),
    (-1.8, 0.71677728344),
    (-1.7, 0.71941309224),
    (-1.6, 0.72205347242),
    (-1.5, 0.72469817317),
    (-1.4, 0.7273469395),
    (-1.3, 0.72999951243),
    (-1.2, 0.73265562946),
    (-1.1, 0.7353150243),
    (-1.0, 0.73797742761),
    (-0.9, 0.74064256705),
    (-0.8, 0.74331016751),
    (-0.7, 0.7459799514),
    (-0.6, 0.74865163909),
    (-0.5, 0.75132494903),
    (-0.4, 0.75399959798),
    (-0.3, 0.75667530153),
    (-0.2, 0.75935177424),
    (-0.1, 0.76202873001),
    (0.0, 0.76470588235),
    (0.1, 0.7673829447),
    (0.2, 0.77005963068),
    (0.3, 0.77273565461),
    (0.4, 0.77541073144),
    (0.5, 0.77808457747),
    (0.6, 0.78075691027),
    (0.7, 0.78342744932),
    (0.8, 0.78609591597),
    (0.9, 0.788762034),
    (1.0, 0.79142552969),
    (1.1, 0.79408613226),
    (1.2, 0.79674357391),
    (1.3, 0.79939759037),
    (1.4, 0.80204792085),
    (1.5, 0.80469430843),
    (1.6, 0.80733650032),
    (1.7, 0.80997424785),
    (1.8, 0.81260730696),
    (1.9, 0.81523543815),
    (2.0, 0.81785840681),
    (2.1, 0.82047598323),
    (2.2, 0.82308794296),
    (2.3, 0.82569406676),
    (2.4, 0.82829414081),
    (2.5, 0.83088795675),
    (2.6, 0.8334753119),
    (2.7, 0.83605600931),
    (2.8, 0.83862985772),
    (2.9, 0.84119667177),
    (3.0, 0.84375627202),
    (3.1, 0.84630848491),
    (3.2, 0.84885314284),
    (3.3, 0.85139008425),
    (3.4, 0.85391915357),
    (3.5, 0.85644020114),
    (3.6, 0.85895308337),
    (3.7, 0.86145766254),
    (3.8, 0.86395380691),
    (3.9, 0.86644139059),
    (4.0, 0.86892029358),
    (4.1, 0.87139040159),
    (4.2, 0.87385160607),
    (4.3, 0.87630380417),
    (4.4, 0.87874689855),
    (4.5, 0.8811807974),
    (4.6, 0.8836054143),
    (4.7, 0.88602066817),
    (4.8, 0.88842648314),
    (4.9, 0.89082278844),
    (5.0, 0.89320951837),
    (5.1, 0.89558661211),
    (5.2, 0.89795401365),
    (5.3, 0.90031167166),
    (5.4, 0.90265953944),
    (5.5, 0.9049975747),
    (5.6, 0.90732573954),
    (5.7, 0.90964400026),
    (5.8, 0.91195232733),
    (5.9, 0.91425069513),
    (6.0, 0.91653908203),
    (6.1, 0.91881747005),
    (6.2, 0.92108584497),
    (6.3, 0.92334419597),
    (6.4, 0.92559251573),
    (6.5, 0.92783080021),
    (6.6, 0.93005904852),
    (6.7, 0.93227726285),
    (6.8, 0.93448544835),
    (6.9, 0.93668361302),
    (7.0, 0.93887176758),
    (7.1, 0.94104992537),
    (7.2, 0.9432181023),
    (7.3, 0.94537631667),
    (7.4, 0.94752458909),
    (7.5, 0.94966294241),
    (7.6, 0.9517914016),
    (7.7, 0.95390999367),
    (7.8, 0.95601874754),
    (7.9, 0.95811769404),
    (8.0, 0.96020686568),
    (8.1, 0.96228629674),
    (8.2, 0.96435602299),
    (8.3, 0.96641608179),
    (8.4, 0.96846651193),
    (8.5, 0.97050735351),
    (8.6, 0.97253864795),
    (8.7, 0.9745604379),
    (8.8, 0.9765727671),
    (8.9, 0.97857568043),
    (9.0, 0.98056922374),
    (9.1, 0.98255344384),
    (9.2, 0.98452838843),
    (9.3, 0.98649410604),
    (9.4, 0.98845064599),
    (9.5, 0.99039805829),
    (9.6, 0.99233639364),
    (9.7, 0.99426570335),
    (9.8, 0.9961860393),
    (9.9, 0.99809745389),
    (10.0, 1.0),
];

/// Level 0 to 1 for a dB value; the model's floor and below is zero.
pub fn level_for_db(db: f64) -> f64 {
    if db.is_nan() || db <= MIN_DB {
        return 0.0;
    }
    if db >= MAX_DB {
        return 1.0;
    }
    let i = LAW.partition_point(|(d, _)| *d < db).max(1);
    let (d0, l0) = LAW[i - 1];
    let (d1, l1) = LAW[i];
    l0 + (l1 - l0) * (db - d0) / (d1 - d0)
}

/// dB for a level 0 to 1, rounded to a tenth; the floor for anything at or below minus 90.
pub fn db_for_level(level: f64) -> f64 {
    if level.is_nan() || level <= 0.0 {
        return MIN_DB;
    }
    if level >= 1.0 {
        return MAX_DB;
    }
    let i = LAW.partition_point(|(_, l)| *l < level).max(1);
    let (d0, l0) = LAW[i - 1];
    let (d1, l1) = LAW[i];
    let db = d0 + (d1 - d0) * (level - l0) / (l1 - l0);
    ((db * 10.0).round() / 10.0).clamp(MIN_DB, MAX_DB)
}

/// What a key holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Conv {
    /// Fader or send level, 0 to 1 on the fader law.
    Level,
    /// Mute, 0 or 1.
    Mute,
    /// Solo, 0 or 1.
    Solo,
    /// Pan, 0 to 1 with 0.5 in the middle.
    Pan,
    /// Name, sent with SETS.
    Name,
    /// One bit of the mute group mask.
    MuteGroup(u8),
}

/// One mapped parameter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Binding {
    /// Model path.
    pub path: String,
    /// The mixer's key, for example `i.0.mix`.
    pub key: String,
    /// Conversion.
    pub conv: Conv,
}

/// What the driver learned about the mixer from its state dump.
#[derive(Debug, Clone, Default)]
pub struct Schema {
    bindings: Vec<Binding>,
    by_path: HashMap<String, usize>,
    by_key: HashMap<String, usize>,
}

/// Strip types by the mixer's letter: model prefix, spoken singular, category, group kind.
const TYPES: &[(&str, &str, &str, &str, GroupKind)] = &[
    ("i", "ch", "Input", "Inputs", GroupKind::Channel),
    ("l", "line", "Line in", "Line ins", GroupKind::Channel),
    ("p", "player", "Player", "Players", GroupKind::Channel),
    ("f", "fx", "FX", "FX buses", GroupKind::Bus),
    ("s", "sub", "Subgroup", "Subgroups", GroupKind::Bus),
    ("a", "aux", "Aux", "Auxes", GroupKind::Bus),
    ("v", "vca", "VCA", "VCAs", GroupKind::Dca),
];

impl Schema {
    /// Builds the schema from the keys in the mixer's state dump.
    pub fn from_keys<'a>(keys: impl IntoIterator<Item = &'a str>) -> Self {
        let keys: BTreeSet<&str> = keys.into_iter().collect();
        let mut s = Self::default();
        for (letter, model, ..) in TYPES {
            let mut idx: Vec<usize> = keys
                .iter()
                .filter_map(|k| {
                    let rest = k.strip_prefix(letter)?.strip_prefix('.')?;
                    let (n, leaf) = rest.split_once('.')?;
                    (leaf == "mix").then(|| n.parse().ok()).flatten()
                })
                .collect();
            idx.sort_unstable();
            idx.dedup();
            for n in idx {
                let g = format!("{model}/{:02}", n + 1);
                let k = |leaf: &str| format!("{letter}.{n}.{leaf}");
                s.add(format!("{g}/fader"), k("mix"), Conv::Level);
                for (leaf, conv) in [
                    ("mute", Conv::Mute),
                    ("pan", Conv::Pan),
                    ("solo", Conv::Solo),
                    ("name", Conv::Name),
                ] {
                    if keys.contains(k(leaf).as_str()) || leaf == "name" {
                        s.add(format!("{g}/{leaf}"), k(leaf), conv);
                    }
                }
                // Sends to aux buses and FX buses.
                for (kind, tag) in [("aux", 'a'), ("fx", 'f')] {
                    let mut targets: Vec<usize> = keys
                        .iter()
                        .filter_map(|key| {
                            let rest = key.strip_prefix(&format!("{letter}.{n}.{kind}."))?;
                            let (t, leaf) = rest.split_once('.')?;
                            (leaf == "value").then(|| t.parse().ok()).flatten()
                        })
                        .collect();
                    targets.sort_unstable();
                    for t in targets {
                        s.add(
                            format!("{g}/send/{tag}{:02}/level", t + 1),
                            format!("{letter}.{n}.{kind}.{t}.value"),
                            Conv::Level,
                        );
                    }
                }
            }
        }
        if keys.contains("m.mix") {
            s.add("main/lr/fader".into(), "m.mix".into(), Conv::Level);
            if keys.contains("m.pan") {
                s.add("main/lr/pan".into(), "m.pan".into(), Conv::Pan);
            }
        }
        if keys.contains("mgmask") {
            for g in 1..=MUTE_GROUPS {
                s.add(
                    format!("mutegroup/{g}/mute"),
                    "mgmask".into(),
                    Conv::MuteGroup((g - 1) as u8),
                );
            }
        }
        s
    }

    fn add(&mut self, path: String, key: String, conv: Conv) {
        let i = self.bindings.len();
        self.by_path.insert(path.clone(), i);
        // Several mute groups share one key; the first binding stands for the key.
        self.by_key.entry(key.clone()).or_insert(i);
        self.bindings.push(Binding { path, key, conv });
    }

    /// Binding for a model path.
    pub fn by_path(&self, path: &str) -> Option<&Binding> {
        self.by_path.get(path).map(|&i| &self.bindings[i])
    }

    /// Bindings for a key (one, except for the mute group mask).
    pub fn by_key(&self, key: &str) -> Vec<&Binding> {
        if key == "mgmask" {
            return self.bindings.iter().filter(|b| b.key == key).collect();
        }
        self.by_key.get(key).map(|&i| &self.bindings[i]).into_iter().collect()
    }

    /// Bindings in reading order.
    pub fn bindings(&self) -> &[Binding] {
        &self.bindings
    }

    /// True when the mixer reported at least one fader.
    pub fn is_empty(&self) -> bool {
        self.bindings.is_empty()
    }

    fn default_name(group: &str) -> String {
        let (model, n) = group.split_once('/').unwrap_or((group, ""));
        let n: usize = n.parse().unwrap_or(0);
        match (model, n) {
            ("main", _) => "Main".into(),
            ("line", 1) => "Line in left".into(),
            ("line", 2) => "Line in right".into(),
            ("player", 1) => "Player left".into(),
            ("player", 2) => "Player right".into(),
            _ => TYPES
                .iter()
                .find(|t| t.1 == model)
                .map_or(group.to_string(), |t| format!("{} {n}", t.2)),
        }
    }

    /// Builds the parameter tree. `names` holds mixer names by strip group path.
    pub fn build_tree(&self, names: &HashMap<String, String>) -> ParamTree {
        let strip_name = |g: &str| -> String {
            match names.get(g) {
                Some(n) if !n.trim().is_empty() => n.trim().to_string(),
                _ => Self::default_name(g),
            }
        };
        let mut t = ParamTree::new();
        let group = |t: &mut ParamTree, path: &str, name: &str, kind: GroupKind, parent: Option<&str>| {
            if t.group(path).is_none() {
                t.add_group(Group {
                    path: path.into(),
                    name: name.into(),
                    kind,
                    parent: parent.map(Into::into),
                    roles: BTreeMap::new(),
                });
            }
        };
        for (_, model, _, category, _) in TYPES {
            if self.bindings.iter().any(|b| b.path.starts_with(&format!("{model}/"))) {
                group(&mut t, model, category, GroupKind::Device, None);
            }
        }
        group(&mut t, "main", "Main", GroupKind::Main, None);
        group(&mut t, "mutegroup", "Mute groups", GroupKind::Device, None);
        for b in &self.bindings {
            let (g, leaf) = b.path.rsplit_once('/').expect("paths have a group");
            let def = if let Some((strip, target)) = g.split_once("/send/") {
                let (kind, n) = target.split_at(1);
                let target_group = if kind == "a" {
                    format!("aux/{n}")
                } else {
                    format!("fx/{n}")
                };
                let target_name = strip_name(&target_group);
                let base = format!("{} send to {}", strip_name(strip), target_name);
                let parent = strip.split('/').next().unwrap();
                let strip_kind = strip_kind(parent);
                group(&mut t, strip, &strip_name(strip), strip_kind, Some(parent));
                group(
                    &mut t,
                    &format!("{strip}/send"),
                    "Sends",
                    GroupKind::Device,
                    Some(strip),
                );
                group(
                    &mut t,
                    g,
                    &format!("Send to {target_name}"),
                    GroupKind::Device,
                    Some(&format!("{strip}/send")),
                );
                if let Some(gr) = t.group_mut(strip) {
                    gr.roles.insert(Role::Sends, format!("{strip}/send"));
                }
                let mut d = level_def(&b.path, &format!("{base} level"));
                d.tags = vec!["send".into(), "level".into()];
                d
            } else if let Some(n) = g.strip_prefix("mutegroup/") {
                group(
                    &mut t,
                    g,
                    &format!("Mute group {n}"),
                    GroupKind::Device,
                    Some("mutegroup"),
                );
                let mut d = toggle_def(&b.path, &format!("Mute group {n}"), "muted", "unmuted");
                d.tags = vec!["mute".into(), "mutegroup".into()];
                d
            } else {
                let parent = g.split('/').next().unwrap();
                let sname = strip_name(g);
                group(&mut t, g, &sname, strip_kind(parent), Some(parent));
                let mut d = match leaf {
                    "fader" => {
                        let mut d = level_def(&b.path, &format!("{sname} fader"));
                        d.tags = vec!["fader".into()];
                        d
                    }
                    "mute" => {
                        let mut d = toggle_def(&b.path, &format!("{sname} mute"), "muted", "unmuted");
                        d.tags = vec!["mute".into()];
                        d
                    }
                    "solo" => toggle_def(&b.path, &format!("{sname} solo"), "soloed", "not soloed"),
                    "pan" => {
                        let mut d = ParamDef::new(&b.path, ParamKind::Number, format!("{sname} pan"));
                        d.unit = Unit::Pan;
                        d.range = Some(Range {
                            min: -100.0,
                            max: 100.0,
                        });
                        d.steps = Some(Steps {
                            fine: 2.0,
                            coarse: 10.0,
                        });
                        d.tags = vec!["pan".into()];
                        d
                    }
                    _ => {
                        let mut d = ParamDef::new(&b.path, ParamKind::Text, format!("{sname} name"));
                        d.max_len = Some(NAME_MAX_LEN);
                        d
                    }
                };
                let role = match leaf {
                    "fader" => Some(Role::Fader),
                    "mute" => Some(Role::Mute),
                    "solo" => Some(Role::Solo),
                    "pan" => Some(Role::Pan),
                    "name" => Some(Role::Name),
                    _ => None,
                };
                if let (Some(role), Some(gr)) = (role, t.group_mut(g)) {
                    gr.roles.insert(role, b.path.clone());
                }
                if parent == "main" {
                    d.tags.push("main".into());
                    if leaf == "mute" {
                        d.dangerous = Danger::Confirm;
                    }
                }
                d
            };
            t.add_param(def);
        }
        t
    }
}

fn strip_kind(model: &str) -> GroupKind {
    if model == "main" {
        return GroupKind::Main;
    }
    TYPES.iter().find(|t| t.1 == model).map_or(GroupKind::Device, |t| t.4)
}

fn level_def(path: &str, name: &str) -> ParamDef {
    let mut d = ParamDef::new(path, ParamKind::Level, name);
    d.unit = Unit::Db;
    d.range = Some(Range {
        min: MIN_DB,
        max: MAX_DB,
    });
    d.has_off = true;
    d
}

fn toggle_def(path: &str, name: &str, on: &str, off: &str) -> ParamDef {
    let mut d = ParamDef::new(path, ParamKind::Toggle, name);
    d.toggle_labels = Some(ToggleLabels {
        on: on.into(),
        off: off.into(),
    });
    d
}

/// Parses a value as the mixer writes it: a number, or a number as text.
pub fn parse_number(s: &str) -> Option<f64> {
    s.trim().parse().ok()
}

/// The model value for a key's text, and for a mute group the current mask.
pub fn from_text(conv: Conv, text: &str) -> Option<Value> {
    Some(match conv {
        Conv::Level => Value::Number(db_for_level(parse_number(text)?)),
        Conv::Mute | Conv::Solo => Value::Bool(parse_number(text)? >= 0.5),
        Conv::Pan => Value::Number(((parse_number(text)?.clamp(0.0, 1.0) * 200.0) - 100.0).round()),
        Conv::Name => Value::Text(text.to_string()),
        Conv::MuteGroup(bit) => Value::Bool((parse_number(text)? as i64) >> bit & 1 == 1),
    })
}

/// The text to send for a model value (mute groups are handled by the driver), and the value
/// the mixer will then hold.
pub fn to_text(conv: Conv, value: &Value) -> Result<(String, Value), String> {
    let wrong = || "That value is the wrong type for this parameter.".to_string();
    Ok(match (conv, value) {
        (Conv::Level, Value::Number(db)) => {
            let l = level_for_db(*db);
            (num(l), Value::Number(db_for_level(l)))
        }
        (Conv::Mute | Conv::Solo, Value::Bool(b)) => (u8::from(*b).to_string(), Value::Bool(*b)),
        (Conv::Pan, Value::Number(p)) => {
            let p = p.clamp(-100.0, 100.0).round();
            (num((p + 100.0) / 200.0), Value::Number(p))
        }
        (Conv::Name, Value::Text(s)) => {
            // The mixer's own page strips the separator, shortens and upper-cases names.
            let s: String = s
                .chars()
                .filter(|c| *c != '^' && *c != '\n')
                .take(NAME_MAX_LEN)
                .collect();
            let s = s.to_uppercase();
            (s.clone(), Value::Text(s))
        }
        _ => return Err(wrong()),
    })
}

/// A number the way the mixer's page writes it: plain, up to 8 decimals, no trailing zeros.
pub fn num(x: f64) -> String {
    let s = format!("{x:.8}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s.is_empty() { "0".into() } else { s.to_string() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Schema {
        let mut keys = vec!["m.mix", "m.pan", "mgmask"];
        for k in [
            "i.0.mix",
            "i.0.mute",
            "i.0.pan",
            "i.0.solo",
            "i.0.name",
            "i.0.aux.0.value",
            "i.0.aux.1.value",
            "i.0.fx.0.value",
            "i.1.mix",
            "i.1.mute",
            "a.0.mix",
            "a.0.mute",
            "v.0.mix",
            "v.0.mute",
            "l.0.mix",
            "l.1.mix",
            "i.0.stereoIndex",
        ] {
            keys.push(k);
        }
        Schema::from_keys(keys)
    }

    #[test]
    fn schema_follows_the_keys_it_is_given() {
        let s = sample();
        assert_eq!(s.by_path("ch/01/fader").unwrap().key, "i.0.mix");
        assert_eq!(s.by_path("ch/01/send/a02/level").unwrap().key, "i.0.aux.1.value");
        assert_eq!(s.by_path("ch/01/send/f01/level").unwrap().key, "i.0.fx.0.value");
        assert!(s.by_path("ch/02/pan").is_none(), "no pan key, no pan parameter");
        assert!(s.by_path("ch/03/fader").is_none());
        assert_eq!(s.by_path("aux/01/mute").unwrap().key, "a.0.mute");
        assert_eq!(s.by_path("vca/01/fader").unwrap().key, "v.0.mix");
        assert_eq!(s.by_path("main/lr/fader").unwrap().key, "m.mix");
        assert_eq!(s.by_path("mutegroup/6/mute").unwrap().conv, Conv::MuteGroup(5));
        assert_eq!(s.by_key("mgmask").len(), MUTE_GROUPS);
        assert_eq!(s.by_key("i.0.mix").len(), 1);
        assert!(s.by_key("nothing").is_empty());
        assert!(Schema::from_keys(["firmware"]).is_empty());
    }

    #[test]
    fn fader_law_matches_the_published_points() {
        assert_eq!(level_for_db(10.0), 1.0);
        assert_eq!(level_for_db(-90.0), 0.0);
        assert!((level_for_db(-10.0) - 0.5).abs() < 0.05, "{}", level_for_db(-10.0));
        assert_eq!(db_for_level(0.0), MIN_DB);
        assert_eq!(db_for_level(1.0), MAX_DB);
        // Round trip across the range, to a tenth of a dB.
        for tenth in -899..=100 {
            let db = f64::from(tenth) / 10.0;
            let back = db_for_level(level_for_db(db));
            assert!((back - db).abs() <= 0.11, "{db} came back as {back}");
        }
        // Monotonic.
        let mut last = -1.0;
        for tenth in -900..=100 {
            let l = level_for_db(f64::from(tenth) / 10.0);
            assert!(l >= last);
            last = l;
        }
        // The table's own points are exact: minus 60 is 0.05882352591.
        assert!((level_for_db(-60.0) - 0.058_823_525_91).abs() < 1e-9);
        assert_eq!(db_for_level(0.058_823_525_91), -60.0);
    }

    #[test]
    fn values_convert_both_ways() {
        assert_eq!(from_text(Conv::Mute, "1"), Some(Value::Bool(true)));
        assert_eq!(from_text(Conv::Mute, "0"), Some(Value::Bool(false)));
        assert_eq!(from_text(Conv::Pan, "0.5"), Some(Value::Number(0.0)));
        assert_eq!(from_text(Conv::Pan, "1"), Some(Value::Number(100.0)));
        assert_eq!(from_text(Conv::Name, "Kick"), Some(Value::Text("Kick".into())));
        assert_eq!(from_text(Conv::MuteGroup(2), "5"), Some(Value::Bool(true)));
        assert_eq!(from_text(Conv::MuteGroup(1), "5"), Some(Value::Bool(false)));
        assert_eq!(from_text(Conv::Level, "words"), None);
        let (t, held) = to_text(Conv::Pan, &Value::Number(-100.0)).unwrap();
        assert_eq!((t.as_str(), held), ("0", Value::Number(-100.0)));
        let (t, _) = to_text(Conv::Mute, &Value::Bool(true)).unwrap();
        assert_eq!(t, "1");
        let (t, held) = to_text(Conv::Name, &Value::Text("lead ^vox with a very long name".into())).unwrap();
        assert_eq!(t, "LEAD VOX WITH A VERY");
        assert_eq!(held, Value::Text(t));
        assert!(to_text(Conv::Level, &Value::Bool(true)).is_err());
        assert_eq!(num(0.5), "0.5");
        assert_eq!(num(1.0), "1");
        assert_eq!(num(0.0), "0");
    }

    #[test]
    fn tree_is_complete_and_spoken() {
        let s = sample();
        let mut names = HashMap::new();
        names.insert("ch/01".to_string(), "Kick".to_string());
        let t = s.build_tree(&names);
        assert_eq!(t.param("ch/01/fader").unwrap().name, "Kick fader");
        assert_eq!(t.param("ch/02/mute").unwrap().name, "Input 2 mute");
        assert_eq!(t.param("line/01/fader").unwrap().name, "Line in left fader");
        assert_eq!(
            t.param("ch/01/send/a02/level").unwrap().name,
            "Kick send to Aux 2 level"
        );
        assert_eq!(t.param("ch/01/send/f01/level").unwrap().name, "Kick send to FX 1 level");
        assert_eq!(t.param("main/lr/fader").unwrap().name, "Main fader");
        assert_eq!(t.param("vca/01/fader").unwrap().name, "VCA 1 fader");
        for d in t.params() {
            assert!(s.by_path(&d.path).is_some(), "unmapped {}", d.path);
        }
        for b in s.bindings() {
            assert!(t.param(&b.path).is_some(), "not in tree {}", b.path);
        }
    }
}

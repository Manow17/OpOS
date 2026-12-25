//! The names of days and months and the date pictures of the locales
//! `strftime` knows (LC_TIME): the C locale's, which are the runtimes' own,
//! and those Windows has for [`crate::locale::LOCALES`], without the user's
//! changes.

use crate::locale::Info;

/// Names of days (Sunday first) and months.
#[derive(Debug)]
pub struct Names {
    pub days: [&'static str; 7],
    pub short_days: [&'static str; 7],
    pub months: [&'static str; 12],
    pub short_months: [&'static str; 12],
}

/// LC_TIME data of a locale.
#[derive(Debug)]
pub struct Times {
    pub names: &'static Names,
    /// The names of the two halves of the day (empty in most of Europe).
    pub halves: [&'static str; 2],
    pub short_date: &'static str,
    pub long_date: &'static str,
    pub time: &'static str,
}

const H24: &str = "HH:mm:ss";
const NO_HALVES: [&str; 2] = ["", ""];
const AM_PM: [&str; 2] = ["AM", "PM"];

/// The C locale.
pub static C: Times =
    Times { names: &ENGLISH, halves: AM_PM, short_date: "MM/dd/yy", long_date: "dddd, MMMM dd, yyyy", time: H24 };

const fn times(names: &'static Names, halves: [&'static str; 2], short_date: &'static str, long_date: &'static str, time: &'static str) -> Times {
    Times { names, halves, short_date, long_date, time }
}

static TIMES: [(&str, Times); 11] = [
    ("en-US", times(&ENGLISH, AM_PM, "M/d/yyyy", "dddd, MMMM d, yyyy", "h:mm:ss tt")),
    ("fr-FR", times(&FRENCH, NO_HALVES, "dd/MM/yyyy", "dddd d MMMM yyyy", H24)),
    ("de-DE", times(&GERMAN, NO_HALVES, "dd.MM.yyyy", "dddd, d. MMMM yyyy", H24)),
    ("es-ES", times(&SPANISH, NO_HALVES, "dd/MM/yyyy", "dddd, d' de 'MMMM' de 'yyyy", "H:mm:ss")),
    ("it-IT", times(&ITALIAN, NO_HALVES, "dd/MM/yyyy", "dddd d MMMM yyyy", H24)),
    ("nl-NL", times(&DUTCH, NO_HALVES, "d-M-yyyy", "dddd d MMMM yyyy", H24)),
    ("pt-BR", times(&PORTUGUESE, NO_HALVES, "dd/MM/yyyy", "dddd, d' de 'MMMM' de 'yyyy", H24)),
    ("sv-SE", times(&SWEDISH, NO_HALVES, "yyyy-MM-dd", "'den 'd MMMM yyyy", H24)),
    ("en-GB", times(&ENGLISH, AM_PM, "dd/MM/yyyy", "dd MMMM yyyy", H24)),
    ("de-CH", times(&SWISS_GERMAN, AM_PM, "dd.MM.yyyy", "dddd, d. MMMM yyyy", H24)),
    ("en-NL", times(&ENGLISH, ["am", "pm"], "dd/MM/yyyy", "dddd, d MMMM yyyy", H24)),
];

/// The data of a locale (None: the C locale).
pub fn of(info: Option<&Info>) -> &'static Times {
    let Some(info) = info else { return &C };
    TIMES.iter().find(|(name, _)| *name == info.name).map_or(&C, |(_, t)| t)
}

static ENGLISH: Names = Names {
    days: ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"],
    short_days: ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"],
    months: [
        "January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December",
    ],
    short_months: ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"],
};

static FRENCH: Names = Names {
    days: ["dimanche", "lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi"],
    short_days: ["dim.", "lun.", "mar.", "mer.", "jeu.", "ven.", "sam."],
    months: [
        "janvier", "f\u{E9}vrier", "mars", "avril", "mai", "juin", "juillet", "ao\u{FB}t", "septembre", "octobre", "novembre",
        "d\u{E9}cembre",
    ],
    short_months: [
        "janv.", "f\u{E9}vr.", "mars", "avr.", "mai", "juin", "juil.", "ao\u{FB}t", "sept.", "oct.", "nov.", "d\u{E9}c.",
    ],
};

const GERMAN_DAYS: [&str; 7] = ["Sonntag", "Montag", "Dienstag", "Mittwoch", "Donnerstag", "Freitag", "Samstag"];
const GERMAN_SHORT_DAYS: [&str; 7] = ["So", "Mo", "Di", "Mi", "Do", "Fr", "Sa"];
const GERMAN_MONTHS: [&str; 12] = [
    "Januar", "Februar", "M\u{E4}rz", "April", "Mai", "Juni", "Juli", "August", "September", "Oktober", "November", "Dezember",
];

static GERMAN: Names = Names {
    days: GERMAN_DAYS,
    short_days: GERMAN_SHORT_DAYS,
    months: GERMAN_MONTHS,
    short_months: ["Jan", "Feb", "Mrz", "Apr", "Mai", "Jun", "Jul", "Aug", "Sep", "Okt", "Nov", "Dez"],
};

static SWISS_GERMAN: Names = Names {
    days: GERMAN_DAYS,
    short_days: GERMAN_SHORT_DAYS,
    months: GERMAN_MONTHS,
    short_months: ["Jan", "Feb", "M\u{E4}r", "Apr", "Mai", "Jun", "Jul", "Aug", "Sep", "Okt", "Nov", "Dez"],
};

static SPANISH: Names = Names {
    days: ["domingo", "lunes", "martes", "mi\u{E9}rcoles", "jueves", "viernes", "s\u{E1}bado"],
    short_days: ["do.", "lu.", "ma.", "mi.", "ju.", "vi.", "s\u{E1}."],
    months: [
        "enero", "febrero", "marzo", "abril", "mayo", "junio", "julio", "agosto", "septiembre", "octubre", "noviembre", "diciembre",
    ],
    short_months: ["ene.", "feb.", "mar.", "abr.", "may.", "jun.", "jul.", "ago.", "sep.", "oct.", "nov.", "dic."],
};

static ITALIAN: Names = Names {
    days: ["domenica", "luned\u{EC}", "marted\u{EC}", "mercoled\u{EC}", "gioved\u{EC}", "venerd\u{EC}", "sabato"],
    short_days: ["dom", "lun", "mar", "mer", "gio", "ven", "sab"],
    months: [
        "gennaio", "febbraio", "marzo", "aprile", "maggio", "giugno", "luglio", "agosto", "settembre", "ottobre", "novembre", "dicembre",
    ],
    short_months: ["gen", "feb", "mar", "apr", "mag", "giu", "lug", "ago", "set", "ott", "nov", "dic"],
};

static DUTCH: Names = Names {
    days: ["zondag", "maandag", "dinsdag", "woensdag", "donderdag", "vrijdag", "zaterdag"],
    short_days: ["zo", "ma", "di", "wo", "do", "vr", "za"],
    months: [
        "januari", "februari", "maart", "april", "mei", "juni", "juli", "augustus", "september", "oktober", "november", "december",
    ],
    short_months: ["jan", "feb", "mrt", "apr", "mei", "jun", "jul", "aug", "sep", "okt", "nov", "dec"],
};

static PORTUGUESE: Names = Names {
    days: ["domingo", "segunda-feira", "ter\u{E7}a-feira", "quarta-feira", "quinta-feira", "sexta-feira", "s\u{E1}bado"],
    short_days: ["dom", "seg", "ter", "qua", "qui", "sex", "s\u{E1}b"],
    months: [
        "janeiro", "fevereiro", "mar\u{E7}o", "abril", "maio", "junho", "julho", "agosto", "setembro", "outubro", "novembro", "dezembro",
    ],
    short_months: ["jan", "fev", "mar", "abr", "mai", "jun", "jul", "ago", "set", "out", "nov", "dez"],
};

static SWEDISH: Names = Names {
    days: ["s\u{F6}ndag", "m\u{E5}ndag", "tisdag", "onsdag", "torsdag", "fredag", "l\u{F6}rdag"],
    short_days: ["s\u{F6}n", "m\u{E5}n", "tis", "ons", "tor", "fre", "l\u{F6}r"],
    months: [
        "januari", "februari", "mars", "april", "maj", "juni", "juli", "augusti", "september", "oktober", "november", "december",
    ],
    short_months: ["jan", "feb", "mar", "apr", "maj", "jun", "jul", "aug", "sep", "okt", "nov", "dec"],
};

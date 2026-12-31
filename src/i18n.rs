//! Everything the user can read, in English, Arabic and Turkish.
//!
//! To add a text: add one line to the table below. To add a language: add it
//! to `Language` and give every line one more translation (the compiler checks).
//! `{}` marks a value that is filled in later; keep the same order in all languages.
use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Language {
    #[default]
    English,
    Arabic,
    Turkish,
}

impl Language {
    pub const ALL: [Language; 3] = [Language::English, Language::Arabic, Language::Turkish];

    /// The value in config.ini.
    pub fn code(self) -> &'static str {
        ["en", "ar", "tr"][self as usize]
    }

    /// The name shown in the language list, written in that language.
    pub fn native_name(self) -> &'static str {
        ["English", "العربية", "Türkçe"][self as usize]
    }

    pub fn from_code(code: &str) -> Option<Self> {
        Language::ALL.into_iter().find(|l| l.code() == code)
    }

    pub fn is_right_to_left(self) -> bool {
        self == Language::Arabic
    }
}

static CURRENT: AtomicU8 = AtomicU8::new(0);

pub fn set_language(language: Language) {
    CURRENT.store(language as u8, Ordering::Relaxed);
}

pub fn language() -> Language {
    Language::ALL[CURRENT.load(Ordering::Relaxed) as usize]
}

macro_rules! texts {
    ($($id:ident => [$en:expr, $ar:expr, $tr:expr],)*) => {
        #[derive(Clone, Copy, Debug, PartialEq)]
        pub enum Text { $($id),* }

        impl Text {
            const ALL: &'static [Text] = &[$(Text::$id),*];

            fn translations(self) -> [&'static str; 3] {
                match self { $(Text::$id => [$en, $ar, $tr]),* }
            }

            /// This text in the chosen language, for texts without values.
            pub fn get(self) -> &'static str {
                self.translations()[language() as usize]
            }
        }
    };
}

texts! {
    // menu and window
    BringHere => ["Move headset to this PC", "انقل السماعة إلى هذا الجهاز", "Kulaklığı bu bilgisayara taşı"],
    CheckConnection => ["Check connection", "افحص الاتصال", "Bağlantıyı kontrol et"],
    ChooseHeadset => ["Choose headset", "اختيار السماعة", "Kulaklık seç"],
    RepairHeadset => ["Repair headset on this PC", "إصلاح السماعة على هذا الجهاز", "Bu bilgisayarda kulaklığı onar"],
    OpenWindow => ["Open window...", "فتح الواجهة...", "Pencereyi aç..."],
    OpenLog => ["Open log", "فتح السجل", "Günlüğü aç"],
    Exit => ["Exit", "خروج", "Çıkış"],
    ThisPcName => ["Name of this PC", "اسم هذا الجهاز", "Bu bilgisayarın adı"],
    MainPcAddress => ["Main PC address (empty on the main PC)", "عنوان الجهاز الرئيسي (فارغ على الرئيسي)", "Ana bilgisayar adresi (ana bilgisayarda boş)"],
    Password => ["Password (same on both PCs)", "كلمة السر (نفسها على الجهازين)", "Parola (iki bilgisayarda aynı)"],
    Port => ["Port", "المنفذ", "Port"],
    LanguageLabel => ["Language", "اللغة", "Dil"],
    Headset => ["Headset", "السماعة", "Kulaklık"],
    ThisPcAddress => ["Address of this PC: {}", "عنوان هذا الجهاز: {}", "Bu bilgisayarın adresi: {}"],
    Save => ["Save settings", "حفظ الإعدادات", "Ayarları kaydet"],
    Close => ["Close", "إغلاق", "Kapat"],

    // status
    ConnectedTo => ["Connected: {}", "متصل: {}", "Bağlı: {}"],
    NotConnected => ["Not connected", "غير متصل", "Bağlı değil"],
    NowConnected => ["Now connected: {}", "متصل الآن: {}", "Şimdi bağlandı: {}"],
    Disconnected => ["Connection lost: {}", "انقطع الاتصال مع {}", "Bağlantı koptu: {}"],
    NothingYet => ["No PC has connected yet", "لم يتصل أي جهاز بعد", "Henüz hiçbir bilgisayar bağlanmadı"],
    Checking => ["Checking...", "جاري الفحص...", "Kontrol ediliyor..."],
    Replied => ["{} replied in {} ms", "{} يرد خلال {} ms", "{} {} ms içinde yanıt verdi"],
    LastMessage => ["Connected: {}\nLast message {} seconds ago", "متصل: {}\nآخر رسالة منه قبل {} ثانية", "Bağlı: {}\nSon mesaj {} saniye önce"],
    Moving => ["Moving the headset...", "جاري نقل السماعة...", "Kulaklık taşınıyor..."],
    MovedHere => ["Headset connected to this PC", "السماعة متصلة بهذا الجهاز", "Kulaklık bu bilgisayara bağlandı"],
    Repaired => ["Headset services switched on again", "أعيد تفعيل خدمات السماعة", "Kulaklık hizmetleri yeniden açıldı"],
    AlreadyMoving => ["A switch is already running, please wait", "عملية النقل جارية، انتظر قليلا", "Taşıma sürüyor, lütfen bekleyin"],

    // problems
    WaitForSwitch => ["Wait until the headset has moved", "انتظر حتى ينتهي نقل السماعة", "Kulaklık taşınana kadar bekleyin"],
    HotkeyTaken => ["Ctrl+Alt+H is used by another program", "Ctrl+Alt+H مستخدم من برنامج آخر", "Ctrl+Alt+H başka bir program tarafından kullanılıyor"],
    AlreadyRunning => ["BtSwitch is already running, see the icon next to the clock", "البرنامج يعمل بالفعل، انظر الأيقونة بجانب الساعة", "BtSwitch zaten çalışıyor, saatin yanındaki simgeye bakın"],
    BadPort => ["The port number is not valid", "رقم المنفذ غير صحيح", "Port numarası geçersiz"],
    ShortPassword => ["The password needs at least {} characters", "كلمة السر يجب أن تكون {} أحرف على الأقل", "Parola en az {} karakter olmalı"],
    ChooseHeadsetFirst => ["Choose the headset on the main PC first", "اختر السماعة على الجهاز الرئيسي أولا", "Önce ana bilgisayarda kulaklığı seçin"],
    NotPaired => ["'{}' is not paired with this PC", "'{}' غير مقترنة بهذا الجهاز", "'{}' bu bilgisayarla eşleştirilmemiş"],
    RadioOff => ["Bluetooth is off and could not be turned on, turn it on yourself", "البلوتوث مطفأ ولم أستطع تشغيله، شغله يدويا", "Bluetooth kapalı ve açılamadı, elle açın"],
    BluetoothError => ["Bluetooth error {}", "خطأ بلوتوث {}", "Bluetooth hatası {}"],
    ConnectFailed => ["The headset did not connect. Make sure it is on and nearby, then try again", "السماعة لم تتصل، تأكد أنها شغالة وقريبة ثم أعد المحاولة", "Kulaklık bağlanmadı. Açık ve yakında olduğundan emin olup tekrar deneyin"],
    OtherNotConnected => ["The other PC is not connected", "الجهاز الآخر غير متصل", "Diğer bilgisayar bağlı değil"],
    OtherSaid => ["{}: {}", "{}: {}", "{}: {}"],
    LostOther => ["Lost the connection to {}", "انقطع الاتصال بـ {}", "{} ile bağlantı koptu"],
    OtherBusy => ["The main PC is busy, try again in a moment", "الجهاز الرئيسي مشغول، حاول بعد لحظة", "Ana bilgisayar meşgul, birazdan tekrar deneyin"],
    Unreachable => ["Cannot reach {}. Check the address, the firewall and the VPN", "لا أستطيع الوصول إلى {}، تأكد من العنوان وجدار الحماية والـVPN", "{} adresine ulaşılamıyor. Adresi, güvenlik duvarını ve VPN'i kontrol edin"],
    Closed => ["{} closed the connection. Check the password and the version", "{} أغلق الاتصال، تأكد من كلمة السر والإصدار", "{} bağlantıyı kapattı. Parolayı ve sürümü kontrol edin"],
    NoAnswer => ["The main PC did not answer. Check the password and the version", "الجهاز الرئيسي لم يرد، تأكد من كلمة السر والإصدار", "Ana bilgisayar yanıt vermedi. Parolayı ve sürümü kontrol edin"],
    Rejected => ["Rejected a connection from {}. Check the password and the version", "محاولة اتصال مرفوضة من {}، تأكد من كلمة السر والإصدار", "{} adresinden gelen bağlantı reddedildi. Parolayı ve sürümü kontrol edin"],
    Other => ["{}", "{}", "{}"],
}

/// A text plus its values. It is translated only when shown, so each PC sees
/// it in its own language even when it came from the other PC.
#[derive(Clone, Debug, PartialEq)]
pub struct Message {
    pub text: Text,
    pub values: Vec<String>,
}

fn fill(template: &str, values: &[String]) -> String {
    let mut parts = template.split("{}");
    let mut result = parts.next().unwrap_or_default().to_string();
    for (i, part) in parts.enumerate() {
        result.push_str(values.get(i).map_or("", String::as_str));
        result.push_str(part);
    }
    result
}

impl Message {
    pub fn new(text: Text) -> Self {
        Message {
            text,
            values: Vec::new(),
        }
    }

    /// Adds the value for the next `{}`.
    pub fn with(mut self, value: impl ToString) -> Self {
        self.values.push(value.to_string());
        self
    }

    /// "NAME: what that PC reported". The report stays untranslated inside,
    /// so it can travel on and still be shown in the reader's language.
    pub fn from_other_pc(name: String, report: &Message) -> Self {
        let mut message = Message::new(Text::OtherSaid).with(name);
        message.values.extend(report.encode().split('\t').map(String::from));
        message
    }

    /// For the log file, which is always English.
    pub fn english(&self) -> String {
        self.render(Language::English)
    }

    fn render(&self, language: Language) -> String {
        let template = self.text.translations()[language as usize];
        if self.text == Text::OtherSaid && self.values.len() > 1 {
            let report = Message::decode(&self.values[1..].join("\t")).render(language);
            return fill(template, &[self.values[0].clone(), report]);
        }
        fill(template, &self.values)
    }

    /// Form used between the two PCs: `Id TAB value TAB value`.
    pub fn encode(&self) -> String {
        std::iter::once(format!("{:?}", self.text))
            .chain(self.values.iter().cloned())
            .collect::<Vec<_>>()
            .join("\t")
    }

    pub fn decode(line: &str) -> Self {
        let mut parts = line.split('\t');
        let id = parts.next().unwrap_or_default();
        match Text::ALL.iter().find(|text| format!("{text:?}") == id) {
            Some(&text) => Message {
                text,
                values: parts.map(String::from).collect(),
            },
            None => Message::new(Text::Other).with(line),
        }
    }
}

/// In the chosen language.
impl std::fmt::Display for Message {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.render(language()))
    }
}

impl From<Text> for Message {
    fn from(text: Text) -> Self {
        Message::new(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_language_has_the_same_placeholders() {
        for text in Text::ALL {
            let counts: Vec<_> = text.translations().iter().map(|t| t.matches("{}").count()).collect();
            assert!(counts.iter().all(|&c| c == counts[0]), "{text:?}");
            assert!(text.translations().iter().all(|t| !t.is_empty()), "{text:?}");
        }
    }

    #[test]
    fn message_survives_the_network() {
        let message = Message::new(Text::NotPaired).with("My {} Buds");
        assert_eq!(Message::decode(&message.encode()), message);
        assert_eq!(message.english(), "'My {} Buds' is not paired with this PC");
    }

    #[test]
    fn report_from_the_other_pc_is_translated_by_the_reader() {
        let report = Message::new(Text::NotPaired).with("Buds");
        let message = Message::from_other_pc("Laptop".into(), &report);
        let received = Message::decode(&message.encode());
        assert_eq!(received.english(), "Laptop: 'Buds' is not paired with this PC");
        assert_eq!(
            received.render(Language::Turkish),
            "Laptop: 'Buds' bu bilgisayarla eşleştirilmemiş"
        );
    }

    #[test]
    fn unknown_text_is_shown_as_it_is() {
        assert_eq!(Message::decode("old version error").english(), "old version error");
    }
}

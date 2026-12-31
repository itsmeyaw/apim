//! Mockoon's rename of template faker methods for migration 29 (`fakerv8-migration.ts` and
//! `faker-migration-map.constants.ts`).
//!
//! Derived from Mockoon, MIT license, see `THIRD_PARTY_NOTICES.md`.

use regress::Regex;

/// Old method, new method (empty: the whole placeholder is removed) and extra arguments. The order
/// matters, each rename sees the result of the ones before it.
const RENAMES: &[(&str, &str, &str)] = &[
    ("name.firstName", "person.firstName", ""),
    ("name.lastName", "person.lastName", ""),
    ("name.middleName", "person.middleName", ""),
    ("name.fullName", "person.fullName", ""),
    ("name.gender", "person.gender", ""),
    ("name.sex", "person.sex", ""),
    ("name.sexType", "person.sexType", ""),
    ("name.prefix", "person.prefix", ""),
    ("name.suffix", "person.suffix", ""),
    ("name.jobTitle", "person.jobTitle", ""),
    ("name.jobDescriptor", "person.jobDescriptor", ""),
    ("name.jobArea", "person.jobArea", ""),
    ("name.jobType", "person.jobType", ""),
    ("name.findName", "person.fullName", ""),
    ("address.buildingNumber", "location.buildingNumber", ""),
    (
        "address.cardinalDirection",
        "location.cardinalDirection",
        "",
    ),
    ("address.city", "location.city", ""),
    ("address.cityName", "location.city", ""),
    ("address.country", "location.country", ""),
    ("address.countryCode", "location.countryCode", ""),
    ("address.county", "location.county", ""),
    ("address.direction", "location.direction", ""),
    ("address.faker", "location.faker", ""),
    ("address.latitude", "location.latitude", ""),
    ("address.longitude", "location.longitude", ""),
    (
        "address.nearbyGPSCoordinate",
        "location.nearbyGPSCoordinate",
        "",
    ),
    ("address.ordinalDirection", "location.ordinalDirection", ""),
    ("address.secondaryAddress", "location.secondaryAddress", ""),
    ("address.state", "location.state", ""),
    ("address.stateAbbr", "location.state", "abbreviated=true"),
    ("address.street", "location.street", ""),
    ("address.streetAddress", "location.streetAddress", ""),
    ("address.streetName", "location.street", ""),
    ("address.timeZone", "location.timeZone", ""),
    ("address.zipCode", "location.zipCode", ""),
    ("address.zipCodeByState", "location.zipCode", ""),
    ("address.cityPrefix", "", ""),
    ("address.citySuffix", "", ""),
    ("address.streetPrefix", "", ""),
    ("address.streetSuffix", "", ""),
    ("commerce.color", "color.human", ""),
    ("company.companyName", "company.name", ""),
    ("company.bs", "company.buzzPhrase", ""),
    ("company.bsAdjective", "company.buzzAdjective", ""),
    ("company.bsBuzz", "company.buzzVerb", ""),
    ("company.bsNoun", "company.buzzNoun", ""),
    ("company.companySuffix", "company.name", ""),
    ("company.suffixes", "company.name", ""),
    ("datatype.array", "", ""),
    ("datatype.bigInt", "number.bigInt", ""),
    ("datatype.datetime", "date.anytime", ""),
    ("datatype.float", "number.float", ""),
    ("datatype.hexadecimal", "number.hex", ""),
    ("datatype.json", "", ""),
    ("datatype.number", "number.int", "max=99999"),
    ("datatype.string", "string.sample", ""),
    ("datatype.uuid", "string.uuid", ""),
    ("fake", "helper.fake", ""),
    ("finance.account", "finance.accountNumber", ""),
    ("finance.masked", "finance.maskedNumber", ""),
    ("git.shortSha", "git.commitSha", r#"length="7""#),
    ("helpers.regexpStyleStringParse", "helpers.fromRegExp", ""),
    ("helpers.repeatString", "", ""),
    (
        "image.abstract",
        "image.urlLoremFlickr",
        r#"category="abstract""#,
    ),
    (
        "image.animals",
        "image.urlLoremFlickr",
        r#"category="animals""#,
    ),
    (
        "image.business",
        "image.urlLoremFlickr",
        r#"category="business""#,
    ),
    ("image.cats", "image.urlLoremFlickr", r#"category="cats""#),
    ("image.city", "image.urlLoremFlickr", r#"category="city""#),
    (
        "image.fashion",
        "image.urlLoremFlickr",
        r#"category="fashion""#,
    ),
    ("image.food", "image.urlLoremFlickr", r#"category="food""#),
    (
        "image.nature",
        "image.urlLoremFlickr",
        r#"category="nature""#,
    ),
    (
        "image.nightlife",
        "image.urlLoremFlickr",
        r#"category="nightlife""#,
    ),
    (
        "image.people",
        "image.urlLoremFlickr",
        r#"category="people""#,
    ),
    (
        "image.sports",
        "image.urlLoremFlickr",
        r#"category="sports""#,
    ),
    (
        "image.technics",
        "image.urlLoremFlickr",
        r#"category="technics""#,
    ),
    (
        "image.transport",
        "image.urlLoremFlickr",
        r#"category="transport""#,
    ),
    ("image.image", "image.url", ""),
    ("image.imageUrl", "image.url", ""),
    ("image.lorempixel", "", ""),
    ("mersenne.rand", "", ""),
    ("mersenne.seed", "", ""),
    ("mersenne.seed_array", "", ""),
    ("faker.phone.phoneNumber", "phone.number", ""),
    ("faker.phone.phoneNumberFormat", "", ""),
    ("faker.phone.phoneFormats", "", ""),
    ("random.alpha", "string.alpha", ""),
    ("random.alphaNumeric", "string.alphanumeric", ""),
    ("random.numeric", "string.numeric", ""),
    ("random.word", "word.sample", ""),
    ("random.words", "word.words", ""),
];

pub(crate) struct Renames(Vec<(Regex, String)>);

impl Renames {
    pub(crate) fn new() -> Self {
        let renames = RENAMES.iter().filter_map(|&(old, new, extra)| {
            // Mockoon's own expression. The "." in `old` is not escaped there either.
            let pattern = [r"(\{{2,3}[^{]*faker[^}]*)", old, r"([^})]*)([^}]*\}{2,3})"].concat();
            let replacement = match (new, extra) {
                ("", _) => String::new(),
                (new, "") => format!("$1{new}$2$3"),
                (new, extra) => format!("$1{new}$2 {extra}$3"),
            };
            // Every pattern is built from the constants above, so all of them compile.
            Regex::new(&pattern).ok().map(|regex| (regex, replacement))
        });
        Self(renames.collect())
    }

    pub(crate) fn apply(&self, text: &mut String) {
        if !text.contains("faker") {
            return;
        }
        for (regex, replacement) in &self.0 {
            if regex.find(text).is_some() {
                *text = regex.replace_all(text, replacement);
            }
        }
    }
}

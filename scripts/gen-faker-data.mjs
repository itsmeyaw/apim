// Writes the word lists of the fake data Helpers, and the table of kinds and shapes their test
// checks against, from the faker.js version Mockoon 9.12.0 uses. faker.js is MIT licensed, see
// THIRD_PARTY_NOTICES.md.
//
//   dir=$(mktemp -d)
//   git clone --depth 1 --branch v9.9.0 https://github.com/faker-js/faker "$dir/faker"
//   npm install --prefix "$dir" @faker-js/faker@9.9.0
//   node scripts/gen-faker-data.mjs "$dir"

import { readFileSync, writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { join, resolve } from 'node:path';

const source = resolve(process.argv[2] ?? '.');
const { fakerEN: faker } = await import(
  createRequire(join(source, 'x.js')).resolve('@faker-js/faker')
);
const root = join(import.meta.dirname, '..', 'crates', 'server');
const defs = faker.rawDefinitions;
// Deprecated names are still names Mockoon accepts.
console.warn = () => {};

/** Lists are sorted, so a longer one is sampled evenly rather than cut. */
const CAP = 100;
const cap = (list) =>
  list.length <= CAP
    ? list
    : Array.from({ length: CAP }, (_, i) => list[Math.floor((i * list.length) / CAP)]);

const sections = new Map();
const add = (name, list) => sections.set(name, cap(list));
const all = (name, list) => sections.set(name, list);
const records = (name, list) => add(name, list.map((item) => JSON.stringify(item)));
/** Repeats each entry as often as its weight says. */
const weighted = (name, list) => {
  const gcd = (a, b) => (b ? gcd(b, a % b) : a);
  const by = list.reduce((found, { weight }) => gcd(found, weight), 0);
  all(name, list.flatMap(({ value, weight }) => Array(weight / by).fill(value)));
};

// Lists whose section is named after the method that picks from them.
const picks = {
  animal: 'dog cat snake bear lion cetacean horse bird cow fish crocodilia insect rabbit rodent type petName:pet_name',
  book: 'author format genre publisher series title',
  color: 'human space',
  commerce: 'department productDescription:product_description',
  company:
    'name:name_pattern catchPhraseAdjective:adjective catchPhraseDescriptor:descriptor ' +
    'catchPhraseNoun:noun buzzAdjective:buzz_adjective buzzVerb:buzz_verb buzzNoun:buzz_noun',
  database: 'column type collation engine',
  date: 'timeZone:time_zone',
  finance: 'transactionType:transaction_type transactionDescription:transaction_description_pattern',
  food:
    'adjective description:description_pattern dish ethnicCategory:ethnic_category fruit ' +
    'ingredient meat spice vegetable',
  hacker: 'abbreviation adjective noun verb ingverb',
  internet: 'jwtAlgorithm:jwt_algorithm userAgent:user_agent_pattern domainSuffix:domain_suffix',
  location:
    'county country continent state timeZone:time_zone city:city_pattern street:street_pattern',
  music: 'album artist genre songName:song_name',
  person:
    'gender sex suffix jobDescriptor:job_descriptor jobArea:job_area jobType:job_type ' +
    'jobTitle:job_title_pattern zodiacSign:western_zodiac_sign bio:bio_pattern',
  system: 'directoryPath:directory_path',
  vehicle: 'manufacturer model type fuel bicycle:bicycle_type',
  word: 'adjective adverb conjunction interjection noun preposition verb',
};
const list = (value) => (typeof value === 'string' ? [value] : value);
for (const [module, names] of Object.entries(picks)) {
  for (const entry of names.split(' ')) {
    const [method, key = method] = entry.split(':');
    add(`${module}.${method}`, list(defs[module][key]));
  }
}
for (const key of ['adjective', 'material', 'product']) {
  const method = key === 'product' ? 'product' : `product${key[0].toUpperCase()}${key.slice(1)}`;
  add(`commerce.${method}`, defs.commerce.product_name[key]);
}
// The phrases name their words as `helpers.mustache` reads them.
add('hacker.phrase', defs.hacker.phrase.map((phrase) => phrase.replaceAll('{{', '{{hacker.')));

records('airline.airline', defs.airline.airline);
records('airline.airplane', defs.airline.airplane);
records('airline.airport', defs.airline.airport);
records('finance.currency', defs.finance.currency);
records('location.language', defs.location.language);
records('science.chemicalElement', defs.science.chemical_element);
records('science.unit', defs.science.unit);
add('science.chemical_element.name', defs.science.chemical_element.map(({ name }) => name));

// Lists named after faker's definitions, which code or a pattern reads.
for (const [name, entries] of Object.entries({
  first_name: defs.person.first_name,
  last_name: defs.person.last_name,
  middle_name: defs.person.middle_name,
  prefix: defs.person.prefix,
})) {
  for (const [sex, values] of Object.entries(entries)) add(`person.${name}.${sex}`, values);
}
weighted('person.full_name_pattern', defs.person.name);
weighted('person.last_name_pattern', defs.person.last_name_pattern.generic);
add('person.bio_part', defs.person.bio_part);
add('person.bio_supporter', defs.person.bio_supporter);
add('company.legal_entity_type', defs.company.legal_entity_type);
for (const key of ['city_prefix', 'city_suffix', 'city_name', 'street_suffix', 'street_name']) {
  add(`location.${key}`, defs.location[key]);
}
add('location.state_abbr', defs.location.state_abbr);
for (const [key, values] of Object.entries(defs.location.direction)) {
  add(`location.direction.${key}`, values);
}
add('location.building_number', defs.location.building_number);
add('location.secondary_address', defs.location.secondary_address);
add('location.zip_format', defs.location.postcode);
for (const [key, value] of Object.entries(defs.location.street_address)) {
  add(`location.street_address.${key}`, [value]);
}
// Codes are few letters each, and a made up or missing one is noticed.
all(
  'location.country_code',
  defs.location.country_code.map((code) => `${code.alpha2} ${code.alpha3} ${code.numeric}`),
);
for (const key of ['month', 'weekday']) {
  add(`date.${key}.wide`, defs.date[key].wide);
  add(`date.${key}.abbr`, defs.date[key].abbr);
}
add('finance.account_type', defs.finance.account_type);
all('finance.creditCardIssuer', Object.keys(defs.finance.credit_card));
for (const [issuer, formats] of Object.entries(defs.finance.credit_card)) {
  add(`finance.credit_card.${issuer}`, formats);
}
add('internet.example_email', defs.internet.example_email);
add('internet.free_email', defs.internet.free_email);
for (const [key, codes] of Object.entries(defs.internet.http_status_code)) {
  all(`internet.http_status_code.${key}`, codes.map(String));
}
for (const [key, emoji] of Object.entries(defs.internet.emoji)) add(`internet.emoji.${key}`, emoji);
add('lorem.word', defs.lorem.word);
add('food.dish_pattern', defs.food.dish_pattern);
for (const [key, formats] of Object.entries(defs.phone_number.format)) {
  add(`phone.format.${key}`, formats);
}
all(
  'system.mime_type',
  Object.entries(defs.system.mime_type).map(([type, { extensions }]) =>
    [type, ...extensions].join(' '),
  ),
);

const iban = readFileSync(join(source, 'faker/src/modules/finance/iban.ts'), 'utf8');
const [formats, iso3166] = iban.slice(iban.indexOf('formats: [')).split('iso3166: [');
all(
  'iban.format_list',
  formats
    .split(/country: '/)
    .slice(1)
    .map((block) => {
      const groups = [...block.matchAll(/type: '(\w)',\s*count: (\d+)/g)];
      return [block.slice(0, 2), ...groups.map(([, type, count]) => `${type}${count}`)].join(' ');
    }),
);
all(
  'iban.iso_3166',
  [...iso3166.split(']')[0].matchAll(/'(\w\w)'/g)].map(([, code]) => code),
);

// A pattern may name a definition, such as `food.ethnic_category`, that a method picks from.
const camel = (name) => name.replace(/_(\w)/g, (_, letter) => letter.toUpperCase());
const rewrite = (entry) =>
  entry.replaceAll(/{{(\w+)\.(\w+_\w+)(?=}})/g, (token, module, key) =>
    !sections.has(`${module}.${key}`) && faker[module]?.[camel(key)]
      ? `{{${module}.${camel(key)}`
      : token,
  );

let text = '# Generated by scripts/gen-faker-data.mjs from @faker-js/faker 9.9.0 (MIT, see\n';
text += '# THIRD_PARTY_NOTICES.md). Do not edit.\n';
for (const name of [...sections.keys()].sort()) {
  const entries = sections.get(name).map(rewrite);
  if (!entries.length || entries.some((entry) => /\n|^==/.test(entry))) {
    throw new Error(`cannot write ${name}`);
  }
  text += `==${name}\n${entries.join('\n')}\n`;
}
writeFileSync(join(root, 'src/template/fake/words.txt'), text);

// Every name of a pattern is a list or a method.
for (const [, token] of text.matchAll(/{{([^}(]+)/g)) {
  const [module, method] = token.split('.');
  if (!sections.has(token) && typeof faker[module]?.[method] !== 'function') {
    throw new Error(`no list or method for {{${token}}}`);
  }
}

// The reference table. Each name is called many times, with arguments only where it needs or
// gains a kind from them: what faker.js is given, and the same as a Template writes it.
const range = { from: '2020-01-01T00:00:00.000Z', to: '2021-01-01T00:00:00.000Z' };
const json = (value) => `'${JSON.stringify(value).replaceAll("'", "\\'")}'`;
const object = [{ a: 'x', b: 'y' }];
const array = ['a', 'b', 'c'];
const templateArray = "(array 'a' 'b' 'c')";
const args = {
  // A date in a `'{...}'` argument is not read, as in Mockoon.
  'date.between': [[range], `from='${range.from}' to='${range.to}'`],
  'date.betweens': [[range], `from='${range.from}' to='${range.to}'`],
  'helpers.arrayElement': [[array], templateArray],
  'helpers.arrayElements': [[array, 2], `${templateArray} 2`],
  'helpers.shuffle': [[array], templateArray],
  'helpers.uniqueArray': [[array, 2], `${templateArray} 2`],
  'helpers.weightedArrayElement': [
    [[{ weight: 1, value: 'a' }]],
    "(array (object weight=1 value='a'))",
  ],
  'helpers.objectKey': [object, json(object[0])],
  'helpers.objectValue': [object, json(object[0])],
  'helpers.objectEntry': [object, json(object[0])],
  'helpers.enumValue': [object, json(object[0])],
  'helpers.rangeToNumber': [[{ min: 1, max: 9 }], json({ min: 1, max: 9 })],
  'helpers.fake': [['{{person.firstName}}'], "(array '{{person.firstName}}')"],
  'helpers.mustache': [['a {{b}}', { b: 'c' }], "'a {{b}}' (object b='c')"],
  'helpers.slugify': [['Hello World!'], "'Hello World!'"],
  'helpers.replaceSymbols': [['##??**'], "'##??**'"],
  'helpers.replaceCreditCardSymbols': [['4###-###L'], "'4###-###L'"],
  'helpers.fromRegExp': [['#[A-Z]{2}[0-9]{3,5}'], "'#[A-Z]{2}[0-9]{3,5}'"],
  'string.fromCharacters': [['abc', 5], "'abc' 5"],
};
// These call a function, which a Template cannot give.
const inert = ['helpers.maybe', 'helpers.multiple'];

const kindOf = (value) => {
  if (value === null || value === undefined) return 'null';
  if (value instanceof Date) return 'date';
  if (Array.isArray(value)) return 'array';
  if (typeof value === 'bigint') return 'number';
  return typeof value;
};
const skeleton = (text) =>
  text.replaceAll(/[A-Z]+/g, 'A').replaceAll(/[a-z]+/g, 'a').replaceAll(/\d+/g, '9');
const bounds = (numbers) => [
  numbers.reduce((a, b) => Math.min(a, b)),
  numbers.reduce((a, b) => Math.max(a, b)),
];

function describe(values) {
  const kinds = [...new Set(values.map(kindOf))];
  if (kinds.length > 1) return { kind: 'any' };
  const [kind] = kinds;
  if (kind === 'string') {
    const shapes = new Set(values.map(skeleton));
    return {
      kind,
      length: bounds(values.map((value) => [...value].length)),
      chars: [...new Set(values.join(''))].sort().join(''),
      ...(shapes.size <= 8 && { shapes: [...shapes].sort() }),
    };
  }
  if (kind === 'number') {
    const numbers = values.map(Number);
    return { kind, range: bounds(numbers), integer: numbers.every(Number.isInteger) };
  }
  if (kind === 'date') {
    // In days from now.
    const days = values.map((value) => (value.getTime() - Date.now()) / 86_400_000);
    return { kind, days: bounds(days).map(Math.round) };
  }
  if (kind === 'array') {
    const items = describe(values.flat(1));
    return { kind, length: bounds(values.map((value) => value.length)), items: items.kind };
  }
  if (kind === 'object') return { kind, keys: Object.keys(values[0]) };
  return { kind };
}

// Some entries are too rare for the calls below to meet every character of them.
const emoji = Object.values(defs.internet.emoji).flat().join('');
const rare = {
  'internet.emoji': emoji,
  'person.bio': emoji,
  'word.sample': defs.word.noun.join(''),
  'word.words': defs.word.noun.join(''),
};

const skip = new Set(['_defaultRefDate', '_randomizer', 'rawDefinitions', 'definitions']);
faker.seed(1);
const reference = [];
for (const [module, methods] of Object.entries(faker)) {
  if (skip.has(module) || typeof methods !== 'object') continue;
  for (const [method, call] of Object.entries(methods)) {
    if (typeof call !== 'function') continue;
    const name = `${module}.${method}`;
    if (inert.includes(name)) {
      reference.push({ name, args: '', kind: 'string', length: [0, 0] });
      continue;
    }
    const [given, template] = args[name] ?? [[], ''];
    // Its text depends on the day, so that of every day of a year is described.
    const on = (day) => (name === 'git.commitDate' ? [{ refDate: Date.UTC(2026, 0, day) }] : given);
    const values = Array.from({ length: 5000 }, (_, index) => call(...on((index % 365) + 1)));
    const entry = { name, args: template, ...describe(values) };
    if (name.startsWith('date.between')) delete entry.days;
    if (rare[name]) entry.chars = [...new Set(entry.chars + rare[name])].sort().join('');
    reference.push(entry);
  }
}
writeFileSync(
  join(root, 'tests/server/faker_reference.json'),
  `[\n${reference.map((entry) => JSON.stringify(entry)).join(',\n')}\n]\n`,
);
console.log(`${reference.length} names, ${sections.size} lists, ${Buffer.byteLength(text)} bytes`);

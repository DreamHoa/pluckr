// 单位表（纯数据和查找，测试见 test/convert.test.mjs）。只收日常会用到的，冷门的（海里、克拉、英石、节、KiB…）不收：
// 换算页列得短，划词也少认错。
// f = 一个这种单位合多少基本单位（长度 米、重量 千克、面积 平方米、体积 升、速度 米/秒）；温度没有 f，单独算。
// code = 缩写（换算页的大字）；没有通用缩写的中国单位写 cn，中文界面只显示名称。
// names = 认得的写法；to = 划词时换成哪个单位；hidden = 只用来认「2 尺 1 寸」，不列在换算页里。
// 不收的写法（容易认错）：大写的 G、M、T、C、F、K（5G、3C、20K），pt（12pt 字号），码（鞋码），迈（有人当英里、有人当公里）。
// 英寸、磅等的定义值照国际单位换算（1 in = 2.54 cm，1 lb = 0.45359237 kg，都是精确值）。

const IN = 0.0254;
const LB = 0.45359237;
const GAL = 3.785411784;

export const UNITS = {
  // 长度
  mm: { kind: "length", f: 0.001, code: "mm", zh: "毫米", en: "millimeters", names: ["mm", "毫米", "millimeter", "millimeters", "millimetre", "millimetres"], to: "in" },
  cm: { kind: "length", f: 0.01, code: "cm", zh: "厘米", en: "centimeters", names: ["cm", "厘米", "公分", "centimeter", "centimeters", "centimetre", "centimetres"], to: "in" },
  m: { kind: "length", f: 1, code: "m", zh: "米", en: "meters", names: ["m", "米", "公尺", "meter", "meters", "metre", "metres"], to: "ft" },
  km: { kind: "length", f: 1000, code: "km", zh: "公里", en: "kilometers", names: ["km", "公里", "千米", "kilometer", "kilometers", "kilometre", "kilometres"], to: "mi" },
  in: { kind: "length", f: IN, code: "in", zh: "英寸", en: "inches", names: ["in", "inch", "inches", '"', "″", "”", "英寸", "英吋", "吋", "寸"], to: "cm" },
  ft: { kind: "length", f: IN * 12, code: "ft", zh: "英尺", en: "feet", names: ["ft", "foot", "feet", "'", "′", "’", "英尺", "英呎", "呎"], to: "m" },
  mi: { kind: "length", f: IN * 63360, code: "mi", zh: "英里", en: "miles", names: ["mi", "mile", "miles", "英里", "哩"], to: "km" },
  chi: { kind: "length", f: 1 / 3, code: "chi", cn: true, zh: "市尺", en: "Chinese feet", names: ["市尺", "尺"], to: "cm" },
  cun: { kind: "length", f: 1 / 30, code: "cun", cn: true, zh: "市寸", en: "Chinese inches", names: [], to: "cm", hidden: true },

  // 重量
  g: { kind: "weight", f: 0.001, code: "g", zh: "克", en: "grams", names: ["g", "克", "gram", "grams"], to: "oz" },
  kg: { kind: "weight", f: 1, code: "kg", zh: "公斤", en: "kilograms", names: ["kg", "kgs", "公斤", "千克", "kilo", "kilos", "kilogram", "kilograms"], to: "lb" },
  jin: { kind: "weight", f: 0.5, code: "jin", cn: true, zh: "斤", en: "Chinese catties", names: ["斤", "市斤"], to: "kg" },
  liang: { kind: "weight", f: 0.05, code: "liang", cn: true, zh: "两", en: "Chinese taels", names: ["两", "市两"], to: "g" },
  oz: { kind: "weight", f: LB / 16, code: "oz", zh: "盎司", en: "ounces", names: ["oz", "盎司", "安士", "ounce", "ounces"], to: "g" },
  lb: { kind: "weight", f: LB, code: "lb", zh: "磅", en: "pounds", names: ["lb", "lbs", "磅", "pound", "pounds"], to: "kg" },

  // 温度
  c: { kind: "temperature", code: "°C", zh: "摄氏度", en: "Celsius", names: ["°C", "℃", "ºC", "˚C", "摄氏度", "度", "celsius", "degrees celsius", "degrees C"], to: "f" },
  f: { kind: "temperature", code: "°F", zh: "华氏度", en: "Fahrenheit", names: ["°F", "℉", "ºF", "˚F", "华氏度", "fahrenheit", "degrees fahrenheit", "degrees F"], to: "c" },

  // 面积
  m2: { kind: "area", f: 1, code: "m²", zh: "平方米", en: "square meters", names: ["m²", "m2", "m^2", "㎡", "平方米", "平米", "平方", "平", "sqm", "sq m"], to: "ft2" },
  ft2: { kind: "area", f: (IN * 12) ** 2, code: "ft²", zh: "平方英尺", en: "square feet", names: ["ft²", "ft2", "ft^2", "sqft", "sq ft", "sq. ft.", "square foot", "square feet", "平方英尺", "平方呎"], to: "m2" },
  mu: { kind: "area", f: 2000 / 3, code: "mu", cn: true, zh: "亩", en: "Chinese acres (mu)", names: ["亩", "市亩"], to: "m2" },
  ha: { kind: "area", f: 1e4, code: "ha", zh: "公顷", en: "hectares", names: ["ha", "公顷", "hectare", "hectares"], to: "mu" },
  acre: { kind: "area", f: 4046.8564224, code: "acre", zh: "英亩", en: "acres", names: ["acre", "acres", "英亩"], to: "m2" },

  // 体积
  ml: { kind: "volume", f: 0.001, code: "mL", zh: "毫升", en: "milliliters", names: ["ml", "mL", "毫升", "cc", "milliliter", "milliliters", "millilitre", "millilitres"], to: "floz" },
  l: { kind: "volume", f: 1, code: "L", zh: "升", en: "liters", names: ["L", "l", "升", "公升", "liter", "liters", "litre", "litres"], to: "gal" },
  floz: { kind: "volume", f: GAL / 128, code: "fl oz", zh: "液盎司（美）", en: "US fluid ounces", names: ["fl oz", "fl. oz.", "floz", "fluid ounce", "fluid ounces", "液盎司", "液体盎司"], to: "ml" },
  cup: { kind: "volume", f: GAL / 16, code: "cup", zh: "杯（美）", en: "US cups", names: ["cup", "cups"], to: "ml" },
  gal: { kind: "volume", f: GAL, code: "gal", zh: "加仑（美）", en: "US gallons", names: ["gal", "gallon", "gallons", "加仑", "美制加仑"], to: "l" },

  // 速度
  kmh: { kind: "speed", f: 1 / 3.6, code: "km/h", zh: "公里/小时", en: "kilometers per hour", names: ["km/h", "kph", "kmh", "公里/小时", "公里每小时", "千米/小时", "千米每小时"], to: "mph" },
  mph: { kind: "speed", f: (IN * 63360) / 3600, code: "mph", zh: "英里/小时", en: "miles per hour", names: ["mph", "mi/h", "英里/小时", "英里每小时"], to: "kmh" },
};

/** 单个字母只认写成这样的大小写（G、M 不是单位） */
export const strict = (name) => /^[a-z]$/i.test(name);

/** 换一个数：从 from 单位换到 to 单位（都是 UNITS 里的键，同一类） */
export function convertUnit(v, from, to) {
  if (from === to) return v;
  if (from === "c" && to === "f") return (v * 9) / 5 + 32;
  if (from === "f" && to === "c") return ((v - 32) * 5) / 9;
  const [a, b] = [UNITS[from], UNITS[to]];
  if (a.kind !== b.kind) throw new Error(`${from} → ${to}`);
  return (v * a.f) / b.f;
}

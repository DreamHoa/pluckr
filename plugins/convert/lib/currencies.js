// 货币表，只收出行、网购、看新闻常见到的。sym = 金额前的符号，names = 金额后的叫法，digits = 显示几位小数（没写是 2）。
// 只有一个「$」按美元；「¥」由界面语言定（parse.js）。
// noPrefix = 代码不能写在数字前面（PHP 8 多半不是钱）。
export const CURRENCIES = {
  CNY: { zh: "人民币", en: "Chinese yuan", sym: ["CN¥", "RMB¥", "RMB"], names: ["RMB", "人民币", "元人民币", "元", "yuan"] },
  USD: { zh: "美元", en: "US dollar", sym: ["US$", "$", "＄"], names: ["美元", "美金", "美刀", "刀", "dollar", "dollars", "US dollars"] },
  EUR: { zh: "欧元", en: "Euro", sym: ["€"], names: ["欧元", "€", "euro", "euros"] },
  JPY: { zh: "日元", en: "Japanese yen", sym: ["JP¥"], names: ["日元", "日圆", "日币", "円", "yen"], digits: 0 },
  GBP: { zh: "英镑", en: "British pound", sym: ["£", "￡"], names: ["英镑"] },
  HKD: { zh: "港元", en: "Hong Kong dollar", sym: ["HK$"], names: ["港元", "港币", "港幣"] },
  TWD: { zh: "新台币", en: "New Taiwan dollar", sym: ["NT$"], names: ["新台币", "新臺幣", "台币", "臺幣"] },
  MOP: { zh: "澳门元", en: "Macanese pataca", sym: ["MOP$"], names: ["澳门元", "澳门币"] },
  KRW: { zh: "韩元", en: "South Korean won", sym: ["₩"], names: ["韩元", "韩币", "韩圆"], digits: 0 },
  SGD: { zh: "新加坡元", en: "Singapore dollar", sym: ["S$"], names: ["新加坡元", "新币", "坡币"] },
  AUD: { zh: "澳元", en: "Australian dollar", sym: ["A$", "AU$"], names: ["澳元", "澳币", "澳大利亚元"] },
  NZD: { zh: "新西兰元", en: "New Zealand dollar", sym: ["NZ$"], names: ["新西兰元", "纽币"] },
  CAD: { zh: "加元", en: "Canadian dollar", sym: ["C$", "CA$"], names: ["加元", "加币", "加拿大元"] },
  CHF: { zh: "瑞士法郎", en: "Swiss franc", names: ["瑞士法郎", "瑞郎"] },
  THB: { zh: "泰铢", en: "Thai baht", sym: ["฿"], names: ["泰铢", "泰币", "baht"] },
  MYR: { zh: "马来西亚林吉特", en: "Malaysian ringgit", sym: ["RM"], names: ["马来西亚林吉特", "林吉特", "令吉", "马币"] },
  VND: { zh: "越南盾", en: "Vietnamese dong", sym: ["₫"], names: ["越南盾", "₫"], digits: 0 },
  IDR: { zh: "印尼盾", en: "Indonesian rupiah", names: ["印尼盾", "印尼卢比"], digits: 0 },
  PHP: { zh: "菲律宾比索", en: "Philippine peso", sym: ["₱"], names: ["菲律宾比索"], noPrefix: true },
  INR: { zh: "印度卢比", en: "Indian rupee", sym: ["₹"], names: ["印度卢比", "卢比"] },
  RUB: { zh: "俄罗斯卢布", en: "Russian ruble", sym: ["₽"], names: ["俄罗斯卢布", "卢布", "₽"] },
  AED: { zh: "阿联酋迪拉姆", en: "UAE dirham", names: ["阿联酋迪拉姆", "迪拉姆"] },
};

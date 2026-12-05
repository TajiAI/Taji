// Each Hotlists country's ISO 3166-1 alpha-2 code (`REGIONS` in plugins/watchlist/ui/hotlists.ts), the name of its flag in `flags/`.
export const CODE_OF: Record<string, string> = {
  USA: "US", Canada: "CA",
  Austria: "AT", Belgium: "BE", Bulgaria: "BG", Switzerland: "CH", Croatia: "HR", Cyprus: "CY", "Czech Republic": "CZ", Germany: "DE",
  Denmark: "DK", Estonia: "EE", Spain: "ES", Finland: "FI", France: "FR", Greece: "GR", Hungary: "HU", Ireland: "IE", Iceland: "IS",
  Italy: "IT", Lithuania: "LT", Latvia: "LV", Luxembourg: "LU", Netherlands: "NL", Norway: "NO", Poland: "PL", Portugal: "PT",
  Serbia: "RS", Russia: "RU", Romania: "RO", Sweden: "SE", Slovenia: "SI", Slovakia: "SK", Turkey: "TR", "United Kingdom": "GB",
  UAE: "AE", Bahrain: "BH", Egypt: "EG", Israel: "IL", Kenya: "KE", Kuwait: "KW", Morocco: "MA", Nigeria: "NG", Qatar: "QA",
  "Saudi Arabia": "SA", Tunisia: "TN", "South Africa": "ZA",
  Argentina: "AR", Brazil: "BR", Chile: "CL", Colombia: "CO", Mexico: "MX", Peru: "PE", Venezuela: "VE",
  Australia: "AU", Bangladesh: "BD", China: "CN", "Hong Kong": "HK", Indonesia: "ID", India: "IN", Japan: "JP",
  "South Korea": "KR", "Sri Lanka": "LK", Malaysia: "MY", "New Zealand": "NZ", Philippines: "PH", Pakistan: "PK", Singapore: "SG",
  Thailand: "TH", Taiwan: "TW", Vietnam: "VN",
};

/** A Hotlists country's name or a code, as the code its flag is named by. */
export const codeOf = (country: string): string => CODE_OF[country] ?? country;

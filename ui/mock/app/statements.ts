/** AAPL's balance sheet and cash flow and XOM's quarterly income in the kernel's `get/fundamentals` shape: per line,
 *  each period's newest value in millions, on the charted lines its `growth_pct`, and its provider where not EDGAR. The figures are made up. */
type Cell = readonly [millions: number, growth: number | null, provider?: string] | null;

const answer = (kind: string, periods: readonly (readonly [string, string, number, number | null])[], lines: Record<string, readonly Cell[]>, symbol = "AAPL") => ({
  rows: periods.flatMap(([period, period_end_date, fiscal_year, fiscal_quarter], i) =>
    Object.entries(lines).flatMap(([line, cells]) => {
      const cell = cells[i];
      if (!cell) return [];
      return [{ symbol, knowable_utc: 1_761_904_886, kind, period, period_end_date, fiscal_year, fiscal_quarter, line, value: `${cell[0]}000000`, unit: "usd", growth_pct: cell[1] === null ? null : String(cell[1]), provider: cell[2] ?? "edgar" }];
    }),
  ),
});

export const AAPL_BALANCE = answer(
  "balance",
  [
    ["annual", "2022-09-24", 2022, null],
    ["annual", "2023-09-30", 2023, null],
    ["annual", "2024-09-28", 2024, null],
    ["annual", "2025-09-27", 2025, null],
    ["quarterly", "2025-06-28", 2025, 3],
    ["quarterly", "2025-09-27", 2025, 4],
    ["quarterly", "2025-12-27", 2026, 1],
    ["quarterly", "2026-03-28", 2026, 2],
    ["quarterly", "2026-06-27", 2026, 3],
  ],
  {
    accounts_payable: [[30000, null], [31000, null], [32000, null], [33000, null], [29000, null], [33000, null], [33500, null], [30000, null], [31500, null]],
    accounts_receivable: [[20000, null], [21000, null], [22000, null], [24000, null], [21500, null], [24000, null], [24500, null], [22500, null], [23000, null]],
    accumulated_other_comprehensive_income: [[-8000, null], [-7500, null], [-7000, null], [-6500, null], [-6800, null], [-6500, null], [-6000, null], [-5500, null], [-5000, null]],
    cash_and_equivalents: [[20000, null], [22000, null], [24000, null], [26000, null], [25000, null], [26000, null], [28000, null], [27000, null], [29000, null]],
    common_stock: [[30000, null], [32000, null], [34000, null], [36000, null], [35000, null], [36000, null], [37000, null], [38000, null], [39000, null]],
    current_portion_of_long_term_debt: [[8000, null], [8500, null], [9000, null], [9500, null], [9000, null], [9500, null], [9000, null], [8500, null], [9000, null]],
    debt_current: [[14000, null], [14500, null], [16000, null], [16500, null], [16000, null], [16500, null], [11000, null], [10500, null], [11000, null]],
    inventories: [[4000, null], [4500, null], [5000, null], [5500, null], [5200, null], [5500, null], [5600, null], [5800, null], [6000, null]],
    long_term_debt_and_capital_lease_obligations: [[45000, null], [44000, null], [43000, null], [42000, null], [42500, null], [42000, null], [41000, null], [40000, null], [39000, null]],
    net_debt: [[39000, null], [36500, null], [35000, null], [32500, null], [33500, null], [32500, null], [24000, null], [23500, null], [21000, null]],
    other_current_assets: [[10000, null], [10500, null], [11000, null], [11500, null], [11200, null], [11500, null], [12000, null], [12500, null], [13000, null]],
    other_current_liabilities: [[25000, null], [26000, null], [27000, null], [28000, null], [26500, null], [28000, null], [29000, null], [27000, null], [28000, null]],
    other_non_current_assets: [[50000, null], [52000, null], [54000, null], [56000, null], [55000, null], [56000, null], [57000, null], [58000, null], [59000, null]],
    other_non_current_liabilities: [[20000, null], [20500, null], [21000, null], [21500, null], [21200, null], [21500, null], [22000, null], [22500, null], [23000, null]],
    other_receivables: [[15000, null], [16000, null], [17000, null], [18000, null], [16500, null], [18000, null], [18500, null], [17000, null], [17500, null]],
    property_plant_equipment_net: [[40000, null], [41000, null], [42000, null], [44000, null], [43000, null], [44000, null], [44500, null], [45000, null], [46000, null]],
    retained_earnings: [[13000, null], [17500, null], [21000, null], [27500, null], [26500, null], [27500, null], [36100, null], [39300, null], [41500, null]],
    shareholders_equity: [[35000, null], [42000, null], [48000, null], [57000, null], [54700, null], [57000, null], [67100, null], [71800, null], [75500, null]],
    short_term_borrowings: [[6000, null], [6000, null], [7000, null], [7000, null], [7000, null], [7000, null], [2000, null], [2000, null], [2000, null]],
    short_term_investments: [[10000, null], [11000, null], [12000, null], [13000, null], [12500, null], [13000, null], [13500, null], [14000, null], [14500, null]],
    total_assets: [[169000, 1.2], [178000, 5.33], [187000, 5.06], [198000, 5.88], [189900, 1.5], [198000, 5.88], [203600, 3.1], [201800, 4.2], [208000, 5.6]],
    total_current_assets: [[79000, null], [85000, null], [91000, null], [98000, null], [91900, null], [98000, null], [102100, null], [98800, null], [103000, null]],
    total_current_liabilities: [[69000, null], [71500, null], [75000, null], [77500, null], [71500, null], [77500, null], [73500, null], [67500, null], [70500, null]],
    total_debt: [[59000, null], [58500, null], [59000, null], [58500, null], [58500, null], [58500, null], [52000, null], [50500, null], [50000, null]],
    total_equity: [[35000, -4.5], [42000, 20.0], [48000, 14.29], [57000, 18.75], [54700, 2.4], [57000, 18.75], [67100, 6.2], [71800, 8.9], [75500, 11.3]],
    total_liabilities: [[134000, 1.8], [136000, 1.49], [139000, 2.21], [141000, 1.44], [135200, 0.9], [141000, 1.44], [136500, -1.2], [130000, -2.4], [132500, -3.3]],
    total_liabilities_and_equity: [[169000, null], [178000, null], [187000, null], [198000, null], [189900, null], [198000, null], [203600, null], [201800, null], [208000, null]],
    total_non_current_assets: [[90000, null], [93000, null], [96000, null], [100000, null], [98000, null], [100000, null], [101500, null], [103000, null], [105000, null]],
    total_non_current_liabilities: [[65000, null], [64500, null], [64000, null], [63500, null], [63700, null], [63500, null], [63000, null], [62500, null], [62000, null]],
  },
);

export const AAPL_CASH_FLOW = answer(
  "cash_flow",
  [
    ["annual", "2022-09-24", 2022, null],
    ["annual", "2023-09-30", 2023, null],
    ["annual", "2024-09-28", 2024, null],
    ["annual", "2025-09-27", 2025, null],
    ["quarterly", "2025-06-28", 2025, 3],
    ["quarterly", "2025-09-27", 2025, 4],
    ["quarterly", "2025-12-27", 2026, 1],
    ["quarterly", "2026-03-28", 2026, 2],
    ["quarterly", "2026-06-27", 2026, 3],
    ["ttm", "2026-06-27", 2026, 3],
  ],
  {
    cash_flow_net_income: [[90000, null], [88000, null], [85000, null], [100000, null], [21000, null], [25000, null], [38000, null], [27000, null], [27500, null], [117500, null]],
    change_in_accounts_payable: [[8000, null], [-1500, null], [5000, null], [800, null], [-3000, null, "yahoo"], [20000, null, "yahoo"], [900, null, "yahoo"], [-10000, null, "yahoo"], [6000, null, "yahoo"], [16900, null, "yahoo"]],
    change_in_accounts_receivable: [[-1500, null], [-1400, null], [-3000, null], [-5500, null], [-1700, null, "yahoo"], [-12000, null, "yahoo"], [-150, null, "yahoo"], [6000, null, "yahoo"], [-800, null, "yahoo"], [-6950, null, "yahoo"]],
    change_in_inventories: [[1200, null], [-1300, null], [-900, null], [1100, null], [400, null, "yahoo"], [100, null, "yahoo"], [-200, null, "yahoo"], [-900, null, "yahoo"], [-3800, null, "yahoo"], [-4800, null, "yahoo"]],
    common_dividends_paid: [[-14000, null], [-14200, null], [-14400, null], [-14600, null], [-4500, null, "yahoo"], [-3600, null, "yahoo"], [-3800, null, "yahoo"], [-4000, null, "yahoo"], [-4200, null, "yahoo"], [-15600, null, "yahoo"]],
    deferred_income_taxes: [[800, null], null, null, null, null, null, null, null, null, null],
    depreciation_depletion_and_amortization: [[10000, null], [10300, null], [10600, null], [10900, null], [2700, null], [2900, null], [3000, null], [3200, null], [3100, null], [12200, null]],
    dividends_paid: [[-14000, null], [-14200, null], [-14400, null], [-14600, null], [-4500, null, "yahoo"], [-3600, null, "yahoo"], [-3800, null, "yahoo"], [-4000, null, "yahoo"], [-4200, null, "yahoo"], [-15600, null, "yahoo"]],
    free_cash_flow: [[105000, 18.5], [94800, -9.71], [103000, 8.65], [94000, -8.74], [22800, -7.5], [25000, 9.8], [47800, 88.2], [25200, 25.4], [29700, 28.9], [127700, null]],
    issuance_of_long_term_debt: [[5000, null], [5000, null], [0, null], [4000, null], null, [0, null, "yahoo"], null, null, null, null],
    net_cash_from_financing_activities: [[-105000, -17.2], [-103000, -1.9], [-115000, 11.65], [-114000, -0.87], [-23500, 30.1], [-26000, -9.8], [-37000, -0.9], [-21000, 22.7], [-31000, -30.5], [-115000, null]],
    net_cash_from_investing_activities: [[-21000, -50.3], [3500, -116.67], [2800, -20.0], [14000, 400.0], [4800, 3500.5], [-2500, -270.2], [-4600, -140.6], [-5800, -300.8], [-7300, -250.4], [-20200, null]],
    net_cash_from_operating_activities: [[115000, 16.8], [105000, -8.7], [112000, 6.67], [106000, -5.36], [26000, -3.1], [28000, 10.2], [50000, 78.4], [27000, 18.9], [32000, 22.0], [137000, null]],
    other_investing_activities: [[-2000, null], [-1300, null], [-1200, null], [-1400, null], [-350, null, "yahoo"], [-600, null, "yahoo"], [-120, null, "yahoo"], [-1700, null, "yahoo"], [-150, null, "yahoo"], [-2570, null, "yahoo"]],
    purchase_of_business: [[-300, null], null, null, null, null, null, null, null, null, null],
    purchase_of_property_plant_and_equipment: [[-10000, null], [-10200, null], [-9000, null], [-12000, null], [-3200, null], [-3000, null], [-2200, null], [-1800, null], [-2300, null], [-9300, null]],
    repurchase_of_stock: [[-85000, null], [-74000, null], [-90000, null], [-86000, null], [-20000, null], [-19000, null], [-23000, null], [-11500, null], [-24000, null], [-77500, null]],
  },
);

/** XOM's quarterly income: EDGAR's revenue, pretax income, taxes and net income, Yahoo filling the rest, each line's TTM
 *  the kernel's sum of its four joined quarters. The figures are made up. */
export const XOM_QUARTERLY_INCOME = answer(
  "income",
  [
    ["quarterly", "2025-06-30", 2025, 2],
    ["quarterly", "2025-09-30", 2025, 3],
    ["quarterly", "2025-12-31", 2025, 4],
    ["quarterly", "2026-03-31", 2026, 1],
    ["quarterly", "2026-06-30", 2026, 2],
    ["ttm", "2026-06-30", 2026, 2],
  ],
  {
    revenue: [[80000, -10.5], [82000, -4.8], [84000, -1.2], [86000, 2.3], [90000, 38.4], [342000, null]],
    cost_of_revenue: [[-60000, null, "yahoo"], [-61000, null, "yahoo"], [-62500, null, "yahoo"], [-63500, null, "yahoo"], [-66000, -19.6, "yahoo"], [-253000, null, "yahoo"]],
    gross_profit: [[20000, null, "yahoo"], [21000, null, "yahoo"], [21500, null, "yahoo"], [22500, null, "yahoo"], [24000, 9.8, "yahoo"], [89000, null, "yahoo"]],
    total_operating_expenses: [[-10000, null, "yahoo"], [-10200, null, "yahoo"], [-10400, null, "yahoo"], [-10600, null, "yahoo"], [-10800, 39.1, "yahoo"], [-42000, null, "yahoo"]],
    operating_income: [[10000, null, "yahoo"], [10800, null, "yahoo"], [11100, null, "yahoo"], [11900, null, "yahoo"], [13200, 62.3, "yahoo"], [47000, null, "yahoo"]],
    total_other_income_expense: [[2000, null, "yahoo"], [2100, null, "yahoo"], [2200, null, "yahoo"], [2300, null, "yahoo"], [2400, -33.6, "yahoo"], [9000, null, "yahoo"]],
    income_before_income_taxes: [[12000, -20.1], [12900, -15.2], [13300, -17.4], [14200, -38.6], [15600, 80.2], [56000, null]],
    equity_in_affiliates: [[1100, null, "yahoo"], [1200, null, "yahoo"], [1100, null, "yahoo"], [1300, null, "yahoo"], [1400, -29.8, "yahoo"], [5000, null, "yahoo"]],
    income_taxes: [[-3600, 17.5], [-3800, 21.3], [-4000, 22.9], [-4200, 29.4], [-4600, -34.8], [-16600, null]],
    noncontrolling_interest: [[250, -16.9], [230, -38.1], [260, -67.2], [280, -9.1], [300, 30.2], [1070, null]],
    consolidated_net_income_loss: [[8400, -22.4], [9100, -12.8], [9300, -16.1], [10000, -43.5], [11000, 100.9], [39400, null]],
  },
  "XOM",
);

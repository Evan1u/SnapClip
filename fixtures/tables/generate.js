// Draws the made-up reports in this folder and writes expected.json.
// Needs Playwright, and Noto Sans SC from the @fontsource package:
//   NODE_PATH=<node_modules> node generate.js
// All names and numbers are invented.
const { chromium } = require('playwright');
const fs = require('fs');
const path = require('path');

const T = (rows, o = {}) => ({ rows, ...o });
const cases = {
  // Empty cells, brackets, dashes, percentages, columns aligned to the right.
  finance: T([
    ['项目', '本期金额', '上期金额', '同比'],
    ['营业收入', '12,345.67', '9,000.00', '37.17%'],
    ['减：营业成本', '8,020.10', '6,310.55', '27.09%'],
    ['退款', '', '(120.50)', '—'],
    ['毛利润', '4,325.57', '2,568.95', '68.38%'],
    ['毛利率', '35.04%', '28.54%', '+6.50%'],
    ['其他', '', '', ''],
    ['净利润', '-1,208.00', '0.00', '—'],
  ], { right: [1, 2, 3], scale: 2, css: 'td{border-bottom:1px solid #ddd}' }),
  // The same kind of report at 100% scaling, small, with a full grid.
  grid: T([
    ['月份', '收入', '成本', '费用', '利润'],
    ['1月', '1,204,300', '803,220', '101,008', '300,072'],
    ['2月', '998,110', '702,118', '99,871', '196,121'],
    ['3月', '1,310,006', '', '110,400', ''],
    ['4月', '1,111,111', '811,017', '107,770', '192,324'],
    ['合计', '4,623,527', '2,316,355', '419,049', '688,517'],
  ], { right: [1, 2, 3, 4], scale: 1, size: 13, css: 'td{border:1px solid #bbb}' }),
  // Leading zeros, long numbers, letters that look like digits, dates.
  codes: T([
    ['订单号', '商品编码', '身份证号', '日期', '数量'],
    ['0012045', 'SKU-O01I', '110101199003070016', '2026-01-05', '1'],
    ['0012046', 'A1O-0OB8', '310104198812120028', '2026-01-12', '12'],
    ['0000347', 'QX-1l0I', '440305200002290034', '2026/2/3', '7'],
    ['0098001', 'E10-5S2Z', '510107197511230045', '1-2', '100'],
  ], { right: [4], scale: 2, css: 'td{border-bottom:1px solid #eee}' }),
  // Several words per cell, no lines at all.
  english: T([
    ['Customer name', 'Account manager', 'Region', 'Total due'],
    ['North Star Trading Ltd', 'Mary Ann Lee', 'East', '$1,250.00'],
    ['Blue Lake', 'Tom O\'Neil', 'South West', '$90.10'],
    ['Acme & Sons <UK>', 'Li Wei', 'North', '$12,004.99'],
    ['Old Mill Bakery', 'Mary Ann Lee', 'East', '€7.5'],
  ], { right: [3], scale: 2 }),
  // White on dark, colored numbers.
  dark: T([
    ['股票', '现价', '涨跌', '涨跌幅', '成交额'],
    ['示例科技', '18.52', '+0.31', '+1.70%', '3.2亿'],
    ['样本能源', '7.06', '-0.12', '-1.67%', '8,801万'],
    ['虚构银行', '5.00', '0.00', '0.00%', '12.6亿'],
  ], { right: [1, 2, 3, 4], scale: 2, css: 'body{background:#1c1c1e;color:#eee}td{border-bottom:1px solid #333}td:nth-child(3){color:#ff5a4f}' }),
  // Text that wraps inside a cell.
  wrapped: T([
    ['编号', '问题描述', '负责人', '状态'],
    ['1', '导出的文件在旧版本里打不开，提示格式不受支持', '张三', '处理中'],
    ['2', '登录页偶尔空白', '李四', '已完成'],
    ['3', '报表里的合计和明细相差一分钱，怀疑是四舍五入造成的', '王五', '待确认'],
  ], { scale: 2, width: [60, 210, 80, 80], css: 'td{border:1px solid #ccc}' }),
  // A title over the table and a heading that spans two columns.
  spanning: T([
    ['2026 年上半年销售汇总', '', '', '', ''],
    ['地区', '第一季度', '', '第二季度', ''],
    ['', '数量', '金额', '数量', '金额'],
    ['华东', '120', '36,000', '135', '40,500'],
    ['华南', '98', '29,400', '101', '30,300'],
    ['西北', '7', '2,100', '', ''],
  ], { right: [], scale: 2, spans: { '0,0': 5, '1,1': 2, '1,3': 2 }, css: 'td{border:1px solid #ccc;text-align:center}' }),
  // Cells that a spreadsheet would run or change.
  formulas: T([
    ['说明', '内容', '备注'],
    ['求和', '=SUM(A1:A3)', '公式'],
    ['电话', '+86 138 0013 8000', '带加号'],
    ['账号', '@finance', '提及'],
    ['负数', '-125.50', '普通数字'],
    ['分数', '1/2', '不是日期'],
  ], { scale: 2, css: 'td{border:1px solid #ccc}' }),
  // Narrow gaps between columns.
  dense: T([
    ['代码', '名称', '1月', '2月', '3月', '4月', '5月', '6月'],
    ['A01', '甲产品', '102', '98', '110', '87', '131', '120'],
    ['A02', '乙产品', '9', '12', '', '8', '15', '11'],
    ['A03', '丙产品', '1,020', '998', '1,104', '870', '1,311', '1,207'],
  ], { right: [2, 3, 4, 5, 6, 7], scale: 1, size: 12, pad: '3px 6px', css: 'td{border:1px solid #ddd}' }),
  // Not tables.
  paragraph: { html: '<p style="width:420px;line-height:1.7">今天上午我们讨论了下一个版本的计划，重点是截图之后的整理工作。大家认为 3 个功能里，序号标注最先做，表格识别放在第 2 步，命令行暂时不做。</p><p style="width:420px;line-height:1.7">下周三之前给出第一版，再根据试用情况决定要不要继续。</p>', scale: 2 },
  list: { html: '<ol style="line-height:1.9"><li>打开设置</li><li>选择“快捷键”</li><li>按下新的组合键，然后保存</li><li>回到桌面试一次</li></ol>', scale: 2 },
  code: { html: '<pre style="font:13px/1.6 monospace">fn main() {\n    let total = 3 + 4;\n    if total > 5 {\n        println!("large: {}", total);\n    }\n}</pre>', scale: 2 },
  chat: { html: '<div style="width:460px;line-height:1.8"><div>小明</div><div>晚上一起吃饭吗？</div><div style="text-align:right">好啊，几点？</div><div>小明</div><div>六点半，老地方见</div><div style="text-align:right">收到</div></div>', scale: 2 },
};

const esc = s => s.replace(/&/g, '&amp;').replace(/</g, '&lt;');
function table(c) {
  let html = '<table>';
  c.rows.forEach((row, y) => {
    html += '<tr>';
    for (let x = 0; x < row.length; x++) {
      const span = c.spans?.[`${y},${x}`] ?? 1;
      const style = `${c.right?.includes(x) ? 'text-align:right;' : ''}${c.width ? `width:${c.width[x]}px;` : ''}`;
      html += `<td colspan="${span}" style="${style}">${esc(row[x])}</td>`;
      x += span - 1;
    }
    html += '</tr>';
  });
  return html + '</table>';
}

(async () => {
  const fonts = path.join(path.dirname(require.resolve('@fontsource/noto-sans-sc/package.json')));
  const css = fs.readFileSync(path.join(fonts, '400.css'), 'utf8').replace(/\.\/files/g, `file://${fonts}/files`);
  const browser = await chromium.launch();
  const expected = {};
  for (const [name, c] of Object.entries(cases)) {
    const page = await browser.newPage({ deviceScaleFactor: c.scale, viewport: { width: 1000, height: 800 } });
    const file = path.join(require('os').tmpdir(), `table-${name}.html`);
    fs.writeFileSync(file, `<meta charset="utf-8"><style>${css}
      body{margin:0;background:#fff;color:#222;font:${c.size ?? 14}px "Noto Sans SC"}
      #box{display:inline-block;padding:12px}table{border-collapse:collapse}
      td{padding:${c.pad ?? '6px 14px'};height:1.4em}${c.css ?? ''}</style><div id="box">${c.html ?? table(c)}</div>`);
    await page.goto('file://' + file);
    await page.evaluate(() => document.fonts.ready);
    await page.locator('#box').screenshot({ path: path.join(__dirname, name + '.png') });
    expected[name] = c.rows ?? null;
    await page.close();
  }
  await browser.close();
  const lines = Object.entries(expected).map(([k, v]) => `  ${JSON.stringify(k)}: ${v ? '[\n' + v.map(r => '    ' + JSON.stringify(r)).join(',\n') + '\n  ]' : 'null'}`);
  fs.writeFileSync(path.join(__dirname, 'expected.json'), `{\n${lines.join(',\n')}\n}\n`);
})();

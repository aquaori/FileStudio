import { chromium } from '@playwright/test';
import { execFileSync, spawn } from 'node:child_process';
import { mkdir, writeFile, stat, mkdtemp } from 'node:fs/promises';
import { resolve, join } from 'node:path';
import { performance } from 'node:perf_hooks';
import { setTimeout as delay } from 'node:timers/promises';
import assert from 'node:assert/strict';
import { createServer } from 'node:net';
import { get } from 'node:http';

const out = resolve('test-results/native');
await mkdir(out, { recursive: true });
const attach = process.argv[2] === '--attach';
const root = attach ? resolve(process.argv[3]) : await mkdtemp(join(out, 'run-'));
const fixture = join(root, '示例项目');
if (!attach) {
await mkdir(fixture);
for (const dir of ['01 设计资料', '02 项目文档', '03 素材', '04 归档']) await mkdir(join(fixture, dir));
for (const [name, size] of [['项目说明.md', 2434], ['预算表.xlsx', 34280], ['开发计划.txt', 6433], ['需求评审.pdf', 210432], ['设计稿.png', 314572], ['Release Notes.txt', 1186], ['file-studio.json', 1382], ['备份.zip', 59212]]) await writeFile(join(fixture, name), Buffer.alloc(size, 'x'));
await writeFile(join(fixture, '01 设计资料', '参考.txt'), 'reference');
}
const port = attach ? Number(process.argv[4]) : await new Promise((resolvePort, reject) => { const server = createServer(); server.on('error', reject); server.listen(0, '127.0.0.1', () => { const port = server.address().port; server.close(() => resolvePort(port)); }); });
const exe = resolve('src-tauri/target/release/file-studio-ui.exe');
const start = performance.now();
const child = attach ? null : spawn(exe, [fixture], {
  cwd: resolve('src-tauri/target/release'),
  stdio: 'ignore',
  env: { ...process.env, FILESTUDIO_UI_DATA_DIR: join(root, 'appdata'), FILESTUDIO_UI_STARTUP_LOG: join(root,'startup.log'), WEBVIEW2_USER_DATA_FOLDER: join(root, 'webview'), WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: '--remote-debugging-port=' + port + ' --remote-debugging-address=127.0.0.1' }
});
if(child) await new Promise((resolve, reject) => { child.once('spawn',resolve); child.once('error',reject); });
const pid = attach ? Number(process.argv[5]) : child.pid;
assert.ok(Number.isInteger(pid) && pid > 0);
let browser;
const report = { pid, fixture, checks: [], screenshots: [], errors: [] };
const mark = name => { report.checks.push(name); console.log('PASS', name); };
async function screenshot(page, name) { const path = join(root, name + '.png'); await page.screenshot({ path, animations: 'disabled' }); report.screenshots.push(path); console.log(path); }
function processTree() {
  const command = '$all=Get-CimInstance Win32_Process; $ids=@(' + pid + '); do {$new=@($all | Where-Object {$_.ParentProcessId -in $ids -and $_.ProcessId -notin $ids} | ForEach-Object ProcessId); $ids += $new} while($new.Count -gt 0); @(Get-Process -Id $ids -ErrorAction SilentlyContinue | Select-Object Id,ProcessName,WorkingSet64,PrivateMemorySize64,CPU) | ConvertTo-Json -Compress';
  const json = JSON.parse(execFileSync('powershell.exe', ['-NoProfile', '-Command', command], { encoding: 'utf8' }));
  const rows = Array.isArray(json) ? json : [json];
  return { rows, workingSetMiB: rows.reduce((n,p)=>n+p.WorkingSet64,0)/1048576, privateCommitMiB: rows.reduce((n,p)=>n+p.PrivateMemorySize64,0)/1048576 };
}
try {
  let endpoint = attach ? 'http://127.0.0.1:' + port : undefined;
  for (let i = 0; !attach && i < 120; i++) {
    try { await new Promise((resolve, reject) => { const req = get('http://127.0.0.1:' + port + '/json/version', res => { res.resume(); if (res.statusCode === 200) resolve(); else reject(new Error(String(res.statusCode))); }); req.on('error', reject); req.setTimeout(800, () => req.destroy(new Error('CDP timeout'))); }); endpoint = 'http://127.0.0.1:' + port; break; } catch {}
    await delay(250);
  }
  assert.ok(endpoint, 'WebView2 CDP endpoint did not appear');
  browser = await chromium.connectOverCDP(endpoint);
  const ctx = browser.contexts()[0];
  let page = ctx.pages()[0];
  if (!page) page = await ctx.waitForEvent('page', { timeout: 15000 });
  page.on('pageerror', e => report.errors.push(String(e)));
  await page.getByText('项目说明.md', { exact: true }).waitFor({ timeout: 20000 });
  report.startupToListingMs = attach ? null : Math.round(performance.now() - start);
  await delay(3000);
  report.idle = processTree();
  mark('Actual native WebView2 loaded fixture from Rust directory IPC');
  await screenshot(page, '01-explorer');
  await page.getByRole('row').filter({ hasText:'项目说明.md' }).click();
  await page.keyboard.press('F2');
  const dialog = page.getByRole('dialog');
  await dialog.getByRole('textbox').fill('项目概览.md');
  await dialog.getByRole('button', { name:'确认', exact:true }).click();
  await page.getByText('项目概览.md', { exact:true }).first().waitFor();
  assert.equal((await stat(join(fixture,'项目概览.md'))).size,2434);
  mark('Rename via UI + actual filesystem');
  await page.getByRole('button', { name:'设置', exact:true }).first().click();
  await page.getByRole('button', { name:'插件管理', exact:true }).click();
  await page.getByRole('switch', { name:'启用空间分析' }).waitFor();
  await screenshot(page,'02-plugin-center-disabled');
  await page.getByRole('switch', { name:'启用空间分析' }).click();
  await page.getByRole('switch', { name:'启用范围搜索' }).click();
  await page.getByRole('button', { name:'完成', exact:true }).click();
  await page.getByRole('button', { name:'空间分析', exact:true }).click();
  await page.getByRole('button', { name:'开始分析', exact:true }).click();
  await page.getByText('已统计逻辑大小', { exact:true }).waitFor();
  await screenshot(page,'03-storage');
  mark('Official storage plugin enabled and invoked from real desktop');
  await page.getByRole('dialog').getByRole('button', { name:'关闭', exact:true }).click();
  await page.getByRole('button', { name:'范围搜索', exact:true }).click();
  await page.getByRole('dialog').getByRole('textbox').fill('参考');
  await page.getByRole('dialog').getByRole('button', { name:'搜索', exact:true }).click();
  await page.getByText('参考.txt', { exact:true }).waitFor();
  await screenshot(page,'04-search');
  mark('Scoped search recurses and returns nested fixture file');
  await page.getByRole('dialog').getByRole('button', { name:'关闭', exact:true }).click();
  await page.getByRole('button', { name:'标签页选项', exact:true }).click();
  await page.getByRole('menuitem', { name:'打开双窗格' }).click();
  await page.locator('.browser-pane').nth(1).getByText('02 项目文档', { exact:true }).dblclick();
  await page.locator('.browser-pane').nth(0).getByText('项目概览.md',{exact:true}).click({button:'right'});
  await page.getByRole('button', {name:'复制到另一窗格',exact:true}).click();
  await page.getByRole('dialog').getByRole('button', {name:'复制',exact:true}).click();
  await page.locator('.browser-pane').nth(1).getByText('项目概览.md',{exact:true}).waitFor();
  assert.equal((await stat(join(fixture,'02 项目文档','项目概览.md'))).size,2434);
  mark('Split-pane copy with explicit preview and native transfer');
  await screenshot(page,'05-split');
  await delay(3000);
  report.afterUse = processTree();
  assert.equal(report.errors.length,0);
} catch (error) {
  report.failure = String(error);
  try { report.failureProcessTree = processTree(); } catch (e) { report.processInspectionError = String(e); }
  // Inspect only the fixture's process tree, and only debugging switches.
  // Avoid uploading full process command lines or unrelated machine data.
  try {
    const ids = report.failureProcessTree?.rows.map(p => p.Id).filter(Number.isInteger) ?? [pid];
    const command = '$ids=@(' + ids.join(',') + '); @(Get-CimInstance Win32_Process | Where-Object {$_.ProcessId -in $ids} | ForEach-Object { [pscustomobject]@{id=$_.ProcessId;name=$_.Name;debugPort=([regex]::Match($_.CommandLine,"--remote-debugging-port(?:=|\\s+)\\d+")).Value;debugAddress=([regex]::Match($_.CommandLine,"--remote-debugging-address(?:=|\\s+)[0-9.]+")).Value} }) | ConvertTo-Json -Compress';
    report.debugSwitches = JSON.parse(execFileSync('powershell.exe',['-NoProfile','-Command',command],{encoding:'utf8'}));
    report.expectedDebugPort = port;
    report.childExitCode = child?.exitCode;
  } catch(e) { report.debugInspectionError=String(e); }
  console.error(error);
  try { const page = browser?.contexts()[0]?.pages()[0]; if (page) await screenshot(page,'99-failure'); } catch {}
  process.exitCode = 1;
} finally {
  await writeFile(join(root,'report.json'), JSON.stringify(report,null,2));
  console.log(JSON.stringify(report,null,2));
  if (browser) await browser.close().catch(()=>{});
  if (!attach) { try { process.kill(pid); } catch {} }
}

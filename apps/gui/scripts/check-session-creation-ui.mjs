import assert from 'node:assert/strict';
import {chromium} from 'playwright-core';

const base=process.env.CREATION_BASE??'http://127.0.0.1:25001/?theme=dark&scene=atlas&items=5';
const browser=await chromium.launch({channel:'chrome',headless:true});
const page=await browser.newPage({viewport:{width:1280,height:850}});
const errors=[];page.on('pageerror',error=>errors.push(error.message));
try{
  await page.goto(base);
  const plus=page.getByRole('button',{name:'新会话',exact:true}).filter({visible:true}).first();
  await plus.click();
  await page.locator('[data-session-creation-tab]').waitFor();
  assert.equal(await page.locator('[data-session-creation-tab]').count(),1,'plus opens one unified creation tab');
  assert.equal(await page.locator('[data-session-creation-header]').count(),1,'creation tab has one shared header');
  assert.equal(await page.getByRole('button',{name:'返回',exact:true}).count(),0,'a top-level creation tab has no second back control');
  assert.equal(await page.locator('[data-new-item]').count(),0,'plus does not open a second new/import menu');

  const machine=page.locator('[data-session-creation-header] [data-import-machines]');
  const selectedBefore=await machine.getAttribute('aria-label');
  await page.getByRole('radio',{name:'导入'}).click();
  await page.locator('[data-import-page]').waitFor();
  assert.equal(await page.locator('[data-session-creation-tab]').count(),1,'import stays inside the same tab');
  assert.equal(await page.locator('[data-session-creation-header]').count(),1,'import keeps the shared header');
  assert.equal(await page.locator('[data-import-controls]').count(),0,'import uses the Atlas body without legacy controls');
  assert.equal(await page.locator('[data-import-sidebar]').count(),0,'the old sidebar route is not mounted');
  assert(await page.locator('.session-import-directory').count()===1,'import uses the workspace directory surface');
  assert(await page.locator('.session-import-agent-icons [data-import-agent-icon]').count()>0,'workspace rows expose agent icons');
  assert.match(await page.locator('.session-import-workspace-summary').first().innerText(),/个会话/,'workspace summary shows session count');
  assert.match(await page.locator('.session-import-entry-state').first().innerText(),/条消息 · /,'session rows show message and size metadata');
  assert.equal(await page.locator('[data-import-select]').first().evaluate(e=>getComputedStyle(e).opacity),'0','selection affordance does not reserve a visible empty point');
  const firstRow=page.locator('[data-import-row] .session-import-entry-main').first();
  await firstRow.click();
  await page.locator('[data-import-peek]').waitFor();
  assert.equal(await page.locator('[data-session-creation-tab]').count(),1,'selecting a session keeps the unified creation tab');
  assert.equal(await page.locator('[data-import-preview]').count(),0,'selecting a session does not open the full transcript tab');
  assert.match(await page.locator('[data-import-peek]').innerText(),/最新消息/,'selection renders the latest-message peek');
  assert.equal(await machine.getAttribute('aria-label'),selectedBefore,'machine selection survives mode switch');

  await page.getByRole('radio',{name:'新建'}).click();
  await page.locator('[data-new-session-form]').waitFor();
  assert.equal(await page.locator('[data-session-creation-tab]').count(),1,'new mode reuses the tab');
  assert.equal(await machine.getAttribute('aria-label'),selectedBefore,'machine selection survives switching back');
  // A creation surface is a real top tab. Closing the tab is its only way
  // out, so the page does not grow a second, sidebar-style back affordance.
  await page.locator('[data-session-tabs] button[aria-label="关闭"]').last().click();
  await page.locator('[data-session-creation-tab]').waitFor({state:'detached'});
  assert.equal(await page.locator('[data-session-creation-tab]').count(),0,'back closes the unified tab cleanly');
  assert.deepEqual(errors,[]);
  console.log('Session creation UI: unified new/import tab, shared machine, single plus route and cleanup passed');
}finally{await browser.close();}

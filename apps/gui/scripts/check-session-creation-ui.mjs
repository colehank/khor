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
  assert.equal(await page.locator('[data-session-creation-body]').evaluate(node=>getComputedStyle(node).overflow),'hidden','creation shell does not become a second scroll owner');
  assert.equal(await page.locator('[data-session-creation-body]').evaluate(node=>getComputedStyle(node).overscrollBehavior),'contain','creation shell contains scroll chaining');
  assert.equal(await page.getByRole('button',{name:'返回',exact:true}).isVisible(),false,'desktop creation keeps the tab close as its exit control');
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
  assert.equal(await page.locator('.session-import-workspace-rows').first().evaluate(node=>getComputedStyle(node).borderLeftStyle),'solid','Atlas keeps a light tree connector between the workspace root and sessions');
  assert.notEqual(await page.locator('.session-import-workspace-rows').first().evaluate(node=>getComputedStyle(node).marginLeft),'0px','Atlas sessions are indented below the workspace root');
  assert.match(await page.locator('.session-import-entry-state').first().innerText(),/条消息 · /,'session rows show message and size metadata');
  assert.equal(await page.locator('[data-import-select]').count(),0,'Atlas rows keep import as an explicit preview action instead of an empty selection point');
  assert.equal(await page.locator('[role="tree"] [role="treeitem"][tabindex="0"]').count(),1,'Atlas tree exposes one roving keyboard tab stop');
  const firstTreeRow=page.locator('[data-import-row] [role="treeitem"]').first();
  await firstTreeRow.focus();await firstTreeRow.press('ArrowDown');
  assert.equal(await page.locator('[data-import-row] [role="treeitem"]').nth(1).evaluate(node=>node===document.activeElement),true,'tree rows support keyboard navigation');
  const firstRow=page.locator('[data-import-row]').filter({hasText:'可导入'}).locator('.session-import-entry-main').first();
  await firstRow.click();
  await page.locator('[data-import-preview]:visible').waitFor();
  assert.equal(await page.locator('[data-session-creation-tab]:visible').count(),0,'selecting a session leaves the creation tab for its preview session');
  assert.equal(await page.locator('[data-import-preview-card]:visible').count(),1,'selecting a session opens a compact preview session');
  assert.equal(await page.locator('[data-import-peek]').count(),0,'selection does not create a second preview panel');
  assert.equal(await page.locator('[data-import-preview-bar]').count(),0,'preview does not add a second bar below the session bar');
  await page.locator('[data-tab-open="new-tab:create"]:visible').click();
  await page.locator('[data-session-creation-tab]:visible').waitFor();
  assert.equal(await page.locator('[data-import-confirm]').isEnabled(),true,'returning to creation keeps the selected import action');
  assert.equal((await page.locator('[data-import-confirm]').innerText()).trim(),'导入','top action follows the current preview row without a batch count');
  assert.equal(await machine.getAttribute('aria-label'),selectedBefore,'machine selection survives mode switch');

  await page.getByRole('radio',{name:'新建'}).click();
  await page.locator('[data-new-session-form]').waitFor();
  assert.equal(await page.locator('[data-session-creation-tab]').count(),1,'new mode reuses the tab');
  assert.equal(await page.locator('[data-session-creation-heading]').count(),0,'new mode does not repeat the session title');
  assert.equal(await machine.getAttribute('aria-label'),selectedBefore,'machine selection survives switching back');
  // A creation surface is a real top tab. Closing the tab is its only way
  // out, so the page does not grow a second, sidebar-style back affordance.
  await page.locator('[data-tab-head]:has([data-tab-open="new-tab:create"]) [data-tab-close]').click();
  await page.locator('[data-session-creation-tab]').waitFor({state:'detached'});
  assert.equal(await page.locator('[data-session-creation-tab]').count(),0,'back closes the unified tab cleanly');
  assert.deepEqual(errors,[]);

  // The phone keeps Atlas mounted and opens the selected row in Khor's
  // session-content sheet. It does not navigate to a second preview tab.
  const mobile=await browser.newPage({viewport:{width:390,height:844},isMobile:true,hasTouch:true});
  const mobileErrors=[];mobile.on('pageerror',error=>mobileErrors.push(error.message));
  try{
    await mobile.goto(base);
    await mobile.getByRole('button',{name:'新会话',exact:true}).click();
    await mobile.locator('[data-session-creation-tab]').waitFor();
    assert.equal(await mobile.locator('[data-session-creation-body]').evaluate(node=>getComputedStyle(node).overflow),'hidden','mobile creation keeps one scroll owner');
    assert.equal(await mobile.locator('[data-session-creation-body]').evaluate(node=>getComputedStyle(node).overscrollBehavior),'contain','mobile creation contains scroll chaining');
    assert.equal(await mobile.locator('[data-session-creation-active]').count(),1,'mobile creation marks its own surface');
    assert.equal(await mobile.locator('[data-session-screen]').count(),1,'mobile creation reuses the session screen');
    assert.equal(await mobile.locator('[data-session-bar]').count(),1,'mobile creation reuses the existing bottom bar');
    // A route transition may retain the previous page in the inert underlay
    // for its exit animation. Only the front screen is user-visible here.
    assert.equal(await mobile.locator('[data-screen-front] [data-side-head]').count(),0,'mobile creation has no landing search header');
    assert.match(await mobile.locator('[data-new-session-embedded-kind]').innerText(),/对话/,'mobile new mode keeps the readable kind labels');
    await mobile.getByRole('radio',{name:'导入'}).click();
    await mobile.locator('[data-import-page]').waitFor();
    assert.equal(await mobile.locator('[data-session-screen]').count(),1,'mobile import keeps the existing session deck');
    assert.equal(await mobile.getByRole('button',{name:'返回',exact:true}).count(),1,'mobile creation keeps a return affordance');
    assert.equal(await mobile.locator('.session-import-session-icon').count()>0,true,'mobile import keeps compact session type marks');
    assert.match(await mobile.locator('.session-import-workspace-summary').first().innerText(),/个会话/,'mobile workspace summary keeps the count');
    await mobile.locator('[data-import-row] .session-import-entry-main').first().click();
    await mobile.locator('[data-import-preview-sheet]:visible').waitFor();
    assert.equal(await mobile.locator('[data-session-creation-tab]:visible').count(),1,'mobile selection keeps the Atlas creation tab visible');
    assert.equal(await mobile.locator('[data-mobile-content-sheet]:visible').count(),1,'mobile selection opens the session-content sheet');
    assert.equal(await mobile.locator('[data-session-bar-under] [data-import-preview-bar]').count(),0,'mobile preview does not add an under-bar row');
    assert.equal(await mobile.locator('[data-import-peek]').count(),0,'mobile selection does not create a second preview panel');
    await mobile.locator('.mobile-content-scrim:visible').click({position:{x:2,y:2}});
    await mobile.locator('[data-deck-pill]:visible').click();
    await mobile.locator('[data-mobile-content-sheet]:visible').waitFor();
    assert.equal(await mobile.locator('[data-import-preview-sheet]:visible').count(),1,'Khor capsule opens the session-content sheet for the selected preview');
    await mobile.locator('.mobile-content-scrim:visible').click({position:{x:2,y:2}});
    await mobile.getByRole('button',{name:'返回',exact:true}).click();
    await mobile.locator('[data-session-creation-tab]:visible').waitFor({state:'detached'});
    assert.deepEqual(mobileErrors,[]);
  }finally{await mobile.close();}
  console.log('Session creation UI: unified new/import tab, shared machine, single plus route and cleanup passed');
}finally{await browser.close();}

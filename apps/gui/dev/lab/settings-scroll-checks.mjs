import assert from 'node:assert/strict';
import path from 'node:path';

/** Settings use the same native viewport and SDK edge as the other readers. */
export async function checkSettingsScroll(browser,{port,report,width=1280,engine='chromium'}) {
  const mobile=width<500,name=`settings-scroll-${engine}-${width}`;
  const context=await browser.newContext({viewport:{width,height:844},isMobile:mobile,hasTouch:mobile});
  const page=await context.newPage(),errors=[],evidence={};page.setDefaultTimeout(12000);
  page.on('pageerror',error=>errors.push(String(error.stack??error)));
  const environment={platform:mobile?'ios':'desktop',theme:'dark',material:'frost',opacity:60,background:'dark',keyboard:0,safeTop:0,safeBottom:0};
  const inspect=()=>page.locator('[data-settings-scroll]:visible').evaluate(view=>{
    const area=view.parentElement,head=document.querySelector('[data-settings-window-head]');
    const rect=view.getBoundingClientRect(),header=head.getBoundingClientRect(),first=view.firstElementChild.firstElementChild.getBoundingClientRect();
    let scrollOwners=0;
    for(let node=view;node&&node.closest('[data-settings-shell]');node=node.parentElement)if(/^(auto|scroll)$/.test(getComputedStyle(node).overflowY))scrollOwners++;
    return {sdk:view.matches('.lg-scroll-view[data-glisse-scroll-edges]'),band:view.hasAttribute('data-band-scroll'),headSDK:head.hasAttribute('data-band-sdk'),depth:parseFloat(getComputedStyle(view).paddingTop),headerHeight:header.height,viewportTop:rect.top,headerTop:header.top,gap:first.top-(header.height?header.bottom:rect.top),scrollOwners,scrollTop:view.scrollTop,available:view.scrollHeight-view.clientHeight,bottomPadding:parseFloat(getComputedStyle(view).paddingBottom),areaBand:area.style.getPropertyValue('--band-h')};
  });
  try {
    await page.goto(`http://127.0.0.1:${port}/?scene=devices&data=fixture&environment=${encodeURIComponent(JSON.stringify(environment))}`);
    await page.locator('[data-nav-more]:not([inert] *):visible,[data-rail-more]:not([inert] *):visible').first().click();
    await page.locator('[data-nav-more-page]:visible').click();
    await page.locator('[data-settings-navigation]:visible').waitFor();
    if(mobile)assert(await page.locator('[data-settings-categories-scroll]').evaluate(view=>view.matches('.lg-scroll-view[data-glisse-scroll-edges]')));
    await page.locator('[data-more-open=session]:not([inert] *):visible').click();
    const view=page.locator('[data-settings-scroll]:visible');await view.waitFor();
    evidence.category=await inspect();
    assert(evidence.category.sdk,'Category contents must use the shared Glisse ScrollArea');
    const checkGeometry=state=>{
      assert.equal(state.scrollOwners,1,'The SDK viewport is the only settings scroll owner');
      assert(state.band&&state.headSDK,'The real header owns the SDK viewport');
      assert(Math.abs(state.depth-state.headerHeight)<1,'SDK padding counts the measured header exactly once');
      assert(Math.abs(state.viewportTop-(state.headerHeight?state.headerTop:state.viewportTop))<1,'Content scrolls behind the header');
      assert(Math.abs(state.gap-8)<1,'The first settings content keeps its existing gap');
    };
    checkGeometry(evidence.category);
    assert.equal(evidence.category.headerHeight>0,mobile,'Wide category roots do not reserve a hidden header');
    assert(evidence.category.available>0);
    const headerBefore=await page.locator('[data-settings-window-head]').boundingBox();
    const distance=Math.min(180,evidence.category.available);
    await view.hover();await page.mouse.wheel(0,distance);
    await page.waitForFunction(distance=>document.querySelector('[data-settings-scroll]')?.scrollTop>=distance-1,distance);
    await page.waitForFunction(()=>document.querySelector('[data-settings-scroll]')?.parentElement.hasAttribute('data-under'));
    evidence.scrolled=await inspect();
    if(headerBefore)assert.deepEqual(await page.locator('[data-settings-window-head]').boundingBox(),headerBefore,'The title stays fixed while settings scroll');
    assert.equal(await view.evaluate(node=>getComputedStyle(node).getPropertyValue('--sticky-fade-strength')),'','No second legacy content fade');
    await page.screenshot({path:path.join(report,name+'-scrolled.png')});
    await page.locator('[data-setting-row-name=term-key-row]').click();
    await page.locator('[data-key-row-list]').waitFor();
    evidence.nested=await inspect();checkGeometry(evidence.nested);
    assert.equal(evidence.nested.scrollTop,0,'The native viewport ref resets an opened subpage');
    assert(evidence.nested.headerHeight>0,'Nested pages keep their navigation header on both faces');
    await page.locator('[data-settings-toolbar] [data-key-row-add]:visible').click();
    await page.locator('[data-key-entry-editor]').waitFor();
    evidence.editor=await inspect();checkGeometry(evidence.editor);
    await page.locator('[data-more-back]:visible').click();await page.locator('[data-key-row-list]').waitFor();
    await page.locator('[data-more-back]:visible').click();await page.locator('[data-setting-row-name=term-key-row]').waitFor();
    evidence.returned=await inspect();checkGeometry(evidence.returned);
    assert.equal(evidence.returned.scrollTop,0);
    assert.equal(evidence.returned.headerHeight>0,mobile,'Removing a nested header also removes its reserved depth');
    assert(await page.evaluate(()=>document.documentElement.scrollHeight<=innerHeight&&document.documentElement.scrollWidth<=innerWidth),'The window does not gain another scrollable page');
    await page.screenshot({path:path.join(report,name+'-returned.png')});
  } catch(error) {
    errors.push(String(error.stack??error));
    await page.screenshot({path:path.join(report,name+'-failure.png')}).catch(()=>{});
  } finally {await context.close();}
  return {name,evidence,errors,passed:errors.length===0};
}

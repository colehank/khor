// Bounded fix for Glisse 1.0.2's WebKit DOM-lens sampling at high DPR.
// No renderer/API fork: retain the two 17-tap passes, prefilter their inputs.
import {createHash} from 'node:crypto';
import {readFileSync,writeFileSync,renameSync} from 'node:fs';
import {createRequire} from 'node:module';
import path from 'node:path';
import {pathToFileURL} from 'node:url';

const original={
 'index.js':'ae5333b33858508fdfd008041da834fe42210357b1fdc79506d59ad574f6bc8f',
 'index.cjs':'245199e47a440849bdc6b27327956df03cf32e2f97c00a790e592bfcbde04359',
};
const patched={
 'index.js':'3aac8e4027732c96964ce958734bedfb1a6c05294bd87d6fc9c66c266cda629f',
 'index.cjs':'faec4affc2c9a0309182c557ffdadf17ee08011b7e225f1faa398a466b16a731',
};
const hash=source=>createHash('sha256').update(source).digest('hex');
const replacements=[
 ['uniform vec2 stride;','uniform vec2 stride;\nuniform float level;'],
 ['texture(under, st + stride * x)','textureLod(under, st + stride * x, level)'],
 ['step(SOFTEN, "stride")','step(SOFTEN, "stride", "level")'],
 ['const deviation = frost * density;',`const deviation = frost * density;
		// khor: prefilter before sparse high-DPR blur sampling (1.0.2).
		const prefilter = () => {
			gl.bindTexture(gl.TEXTURE_2D, seen);
			gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR_MIPMAP_LINEAR);
			gl.generateMipmap(gl.TEXTURE_2D);
		};
		const level = Math.max(0, Math.log2(deviation * 0.375));`],
 ['gl.uniform2f(into(on.soften, steps[1]).stride, deviation / width, 0);',`prefilter();
			const horizontal = into(on.soften, steps[1]);
			gl.uniform1f(horizontal.level, level);
			gl.uniform2f(horizontal.stride, deviation / width, 0);`],
 ['gl.uniform2f(into(on.soften, steps[2]).stride, 0, deviation / height);',`prefilter();
			const vertical = into(on.soften, steps[2]);
			gl.uniform1f(vertical.level, level);
			gl.uniform2f(vertical.stride, 0, deviation / height);`],
];

export function prefilterSource(source,file){
 if(hash(source)!==original[file])throw Error(`Glisse ${file} differs from pinned 1.0.2; review the upstream fix before updating this patch`);
 for(const [before,after]of replacements){
  if(source.split(before).length!==2)throw Error(`Glisse ${file} patch context is not unique: ${before}`);
  source=source.replace(before,after);
 }
 return source;
}

/** Reproduce the pinned upstream entry point for A/B regression fixtures. */
export function upstreamSource(source,file){
 if(hash(source)!==patched[file])throw Error(`Glisse ${file} is not the verified patched entry point`);
 for(const [before,after]of [...replacements].reverse())source=source.replace(after,before);
 if(hash(source)!==original[file])throw Error(`Cannot recover pinned Glisse ${file} for comparison`);
 return source;
}

export function glisseRoot(){
 const require=createRequire(new URL('../package.json',import.meta.url));
 return path.dirname(require.resolve('glisse/package.json'));
}

export function patchGlisse(root=glisseRoot(),checkOnly=false){
 const pkg=JSON.parse(readFileSync(path.join(root,'package.json'),'utf8'));
 if(pkg.version!=='1.0.2')throw Error('Review/remove the WebKit prefilter patch before changing Glisse version');
 // Validate BOTH entry points before writing either one. Repeated installs are safe.
 const changes=Object.keys(original).map(file=>{
  const filename=path.join(root,'dist',file),source=readFileSync(filename,'utf8');
  if(hash(source)===patched[file])return null;
  if(checkOnly)throw Error(`Glisse ${file} lacks the verified WebKit prefilter. Run node scripts/glisse-prefilter.mjs after an install with --ignore-scripts`);
  const result=prefilterSource(source,file);
  if(hash(result)!==patched[file])throw Error(`Unexpected Glisse ${file} patch result`);
  return {filename,result};
 }).filter(Boolean);
 for(const {filename,result}of changes){const temporary=filename+'.khor-patch';writeFileSync(temporary,result);renameSync(temporary,filename);}
 return changes.length;
}

if(process.argv[1]&&pathToFileURL(path.resolve(process.argv[1])).href===import.meta.url){
 const count=patchGlisse(undefined,process.argv.includes('--check'));
 console.log(`Glisse 1.0.2 WebKit prefilter: ${count?'patched both entry points':'verified'}`);
}

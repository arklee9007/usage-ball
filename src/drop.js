// Join the arc to the command bar with two tangent curves, drawing the
// entire silhouette in one pass so there is no seam in the translucent fill.
const extension=452
const clamp=n=>Math.min(1,Math.max(0,n))
function outline(extra) {
  const t=clamp(extra/58)
  const x=78.07, y=13.93
  const neck=91.35+24*t
  const end=91.35+extra
  const r=24.35*t
  const top=46-r
  return 'M '+x+' '+y+
    ' C '+(x+10.5)+' '+(y+10.5)+' '+(neck-10*t)+' '+top+' '+neck+' '+top+' H '+(end-r)+
    ' a '+r+' '+r+' 0 0 1 0 '+(2*r)+' H '+neck+
    ' C '+(neck-10*t)+' '+(92-top)+' '+(x+10.5)+' '+(92-y-10.5)+' '+x+' '+(92-y)+
    ' A 45.35 45.35 0 1 1 '+x+' '+y+' Z'
}
export function mountDrop(root,surface,resize) {
  const drop=document.createElement('div')
  drop.className='drop'
  drop.hidden=true
  drop.innerHTML='<svg class="outline" aria-hidden="true"><path/></svg><div class="commands" role="group" aria-label="快捷操作"></div>'
  root.append(drop)
  const path=drop.querySelector('path'), buttons=drop.querySelector('.commands')
  const strip=root.querySelector('.strip')
  let active=false,level,left,amount=0,closing,opening
  function draw() {
    if(!active)return
    const width=level?surface.width:innerWidth
    const extra=Math.max(0,Math.min(amount,width-92))
    const span=92+extra
    const origin=level?(width-544)/2:0
    drop.style.width=span+'px'
    drop.style.left=origin+'px'
    drop.style.top=level===2?'60px':'0'
    path.setAttribute('d',outline(extra))
    path.setAttribute('transform',left?'translate('+span+' 0) scale(-1 1)':'')
    const reveal=clamp((extra/extension-.35)/.65)
    buttons.style.left=(left?span-538:98)+'px'
    buttons.style.opacity=reveal
    buttons.style.transformOrigin=left?'right':'left'
    buttons.style.transform='scaleX('+(.72+.28*reveal)+')'
    buttons.style.clipPath='inset(0 '+(left?0:100*(1-reveal))+'% 0 '+(left?100*(1-reveal):0)+'%)'
    root.style.setProperty('--orb-x',(origin+(left?extra:0))+'px')
    root.style.setProperty('--orb-y',drop.style.top)
    if(level) {
      const opacity=clamp(extra/100)
      drop.style.opacity=opacity
      root.style.setProperty('--orb-alpha',opacity)
      strip.style.opacity=1-opacity
    }
  }
  window.addEventListener('resize',draw)
  const paint=()=>new Promise(resolve=>requestAnimationFrame(resolve))
  async function animate(open) {
    const from=amount,to=open?extension:0
    const reduced=matchMedia('(prefers-reduced-motion: reduce)').matches
    const duration=reduced?0:left?410:open?310:240
    const nativeMenu=!level&&resize
    // A menu opening to the right keeps the same native origin. On the
    // other side move the window in bounded steps so a delayed compositor
    // frame cannot relocate the entire orb or leave a blank window.
    if(open&&nativeMenu&&!left)await resize(extension,0)
    const start=performance.now()
    const pending=[]
    let progress=0
    do {
      const now=await paint()
      if(open&&closing)return
      const t=duration?clamp((now-start)/duration):1
      const eased=t*t*(3-2*t)
      progress=left&&!reduced?Math.min(eased,progress+1/21):eased
      const next=from+(to-from)*progress
      if(nativeMenu&&left&&open)await resize(next,next)
      amount=next
      draw()
      if(nativeMenu&&!left)await resize(extension,amount)
      if(nativeMenu&&left&&!open) {
        pending.push(amount)
        if(pending.length>2)await resize(pending.shift(),amount)
      }
    }while(progress<1)
    if(!open&&nativeMenu) {
      if(left) {
        for(const extent of pending){await paint();await resize(extent,0)}
      }else await resize(0,0)
    }
  }
  return {
    get active(){return active},
    async open(items) {
      if(active)return
      active=true
      level=surface.level
      left=!level&&surface.opensLeft
      buttons.innerHTML=items.map(([id,label])=>'<button data-command="'+id+'">'+label+'</button>').join('')
      root.dataset.drop=level
      drop.style.opacity=1
      drop.hidden=false
      draw()
      opening=animate(true)
      await opening
      if(!closing) {
        drop.dataset.ready=''
        buttons.firstElementChild.focus({preventScroll:true})
      }
    },
    close() {
      if(!active)return
      if(closing)return closing
      delete drop.dataset.ready
      closing=(async()=>{
        await opening
        await animate(false)
        active=false
        closing=null
        drop.hidden=true
        delete root.dataset.drop
        root.style.removeProperty('--orb-alpha')
        if(level)strip.style.opacity=1
      })()
      return closing
    }
  }
}

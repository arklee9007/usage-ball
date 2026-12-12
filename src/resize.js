const key='usage-ball.expanded-size'
const minWidth=688,minHeight=500
export function preferredSize() {
  try {
    const size=JSON.parse(localStorage.getItem(key))
    if(Array.isArray(size)&&size.length===2&&size.every(Number.isFinite))return size
  } catch(e){console.error(e)}
  return [minWidth,minHeight]
}

// The handles follow the curved rim. Pointer capture keeps a fast drag alive
// even when the cursor outruns the last committed WebView size.
function edgeAt(x,y,w,h,panel) {
  const dx=Math.min(x,w-x),dy=h-y
  const side=x<w/2?'w':'e'
  if(panel&&dx<29&&dy<29&&Math.hypot(28-dx,28-dy)>=17)return 's'+side
  if(panel&&dx<29&&y<29&&Math.hypot(28-dx,28-y)>=17)return 'n'+side
  if(panel&&dy<=8)return 's'
  if(dx<=9)return side
  if(!panel&&dx<46&&Math.hypot(46-dx,y-46)>=38)return side
  return ''
}
export function installResize(root,surface,canStart,apply) {
  let drag=null,queued=null,pending=false,suppress=false
  async function drain() {
    if(pending)return
    pending=true
    try {
      while(queued) {
        const request=queued
        queued=null
        // On contraction WebView2 can still present the larger surface
        // when the HWND clips it. Paint the smaller outline first, as in
        // the stage animation. Let expanding axes wait for native bounds.
        const previous=surface.layout
        const width=Math.min(previous.width,request.size[0])
        const height=Math.min(previous.height,request.size[1])
        if(width<previous.width||height<previous.height) {
          surface.place({...previous,width,height})
          // The first callback precedes the preview paint. Allow two
          // more compositor frames before changing the native clip.
          for(let i=0;i<3;i++)await new Promise(resolve=>requestAnimationFrame(resolve))
        }
        let view
        try { view=await apply(request) }
        finally { surface.place(view??previous) }
        localStorage.setItem(key,JSON.stringify([view.width,view.height]))
      }
    } catch(e){console.error(e)}
    finally {pending=false}
  }
  function hover(ev) {
    const edge=canStart()&&surface.level>0&&root.hasAttribute('data-rest')
      ?edgeAt(ev.clientX,ev.clientY-(surface.level===1?surface.origin[1]:0),surface.width,surface.level===1?92:surface.height,surface.level===2):''
    if(edge)root.dataset.edge=edge
    else delete root.dataset.edge
    return edge
  }
  root.addEventListener('pointerdown',ev=>{
    if(ev.button!==0)return
    const edge=hover(ev)
    suppress=Boolean(edge)
    if(!edge)return
    ev.preventDefault()
    ev.stopImmediatePropagation()
    root.setPointerCapture(ev.pointerId)
    drag={edge,id:ev.pointerId,x:ev.screenX,y:ev.screenY,w:surface.width,h:surface.height}
  },true)
  root.addEventListener('pointermove',ev=>{
    if(!drag){hover(ev);return}
    if(drag.id!==ev.pointerId)return
    const {edge,x,y,w,h}=drag
    const left=edge.endsWith('w')
    const width=edge==='s'?w:w+(ev.screenX-x)*(left?-1:1)
    const top=edge.startsWith('n')
    const height=top?h+y-ev.screenY:edge.startsWith('s')?h+ev.screenY-y:h
    queued={size:[Math.max(minWidth,width),Math.max(minHeight,height)],left,top}
    void drain()
  })
  root.addEventListener('lostpointercapture',ev=>{
    if(drag?.id===ev.pointerId) {
      drag=null
      delete root.dataset.edge
    }
  })
  root.addEventListener('pointerleave',()=>{if(!drag)delete root.dataset.edge})
  root.addEventListener('click',ev=>{
    if(suppress&&ev.detail)ev.stopImmediatePropagation()
  },true)
  return ()=>Boolean(drag||pending)
}

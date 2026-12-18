// Reproducible vector artwork. The site does not depend on remote images or fonts.
export function harbor() {
  let seed = 178
  const rand = () => ((seed = (seed * 16807) % 2147483647) / 2147483647)
  const series = (count, draw) => Array.from({ length: count }, (_, i) => draw(i)).join('\n')
  const integer = n => Math.floor(rand() * n)
  const star = (x,y,r) => `<use href="#star" transform="translate(${x} ${y}) scale(${r})"/>`
  const trees = (x,y,w,h,n) => series(n, i => {
    const offset = i*w/n
    return `<use href="#pine" transform="translate(${Math.round(x+offset)} ${Math.round(y+h*offset/w)}) scale(${(0.32+rand()*.65).toFixed(2)})"/>`
  })
  const waves = series(520, () => {
    const y = integer(140)
    const reflection = rand()<.48
    const span = 70+y*1.55
    const x = reflection ? Math.round(385 - span/2 + rand()*span) : 15 + integer(720)
    return `<path d="M${x} ${451+y}h${integer(52)+3}" stroke="${reflection?'#85e5d6':'#66a5ab'}" opacity=".${integer(38)+6}"/>`
  })
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 780 600" fill="none">
<defs>
 <radialGradient id="mist"><stop stop-color="#2d827e"/><stop offset=".5" stop-color="#175058"/><stop offset="1" stop-color="#0a202c" stop-opacity="0"/></radialGradient>
 <radialGradient id="lamp"><stop stop-color="#fff9cb"/><stop offset=".3" stop-color="#ffc775" stop-opacity=".36"/><stop offset="1" stop-color="#daa15f" stop-opacity="0"/></radialGradient>
 <linearGradient id="water" x2="0" y2="1"><stop stop-color="#226262"/><stop offset=".53" stop-color="#103642"/><stop offset="1" stop-color="#0a202c"/></linearGradient>
 <linearGradient id="jade" x2=".9" y2="1"><stop stop-color="#61cabc"/><stop offset=".43" stop-color="#157676"/><stop offset="1" stop-color="#113446"/></linearGradient>
 <linearGradient id="night" x2=".3" y2="1"><stop stop-color="#103447"/><stop offset="1" stop-color="#09585a"/></linearGradient>
 <linearGradient id="gold" x1="0" y1="0" x2=".82" y2=".95"><stop stop-color="#fdedbd"/><stop offset=".38" stop-color="#f3d28b"/><stop offset=".72" stop-color="#ca9256"/><stop offset="1" stop-color="#ffe9ac"/></linearGradient>
 <linearGradient id="edge"><stop stop-color="white" stop-opacity="0"/><stop offset=".165" stop-color="white"/><stop offset=".94" stop-color="white"/><stop offset="1" stop-color="white" stop-opacity="0"/></linearGradient>
 <mask id="fade"><rect width="780" height="600" fill="url(#edge)"/></mask>
 <path id="star" stroke="none" fill="#ffe6ac" d="M0-1 Q.09-.12 .78 0 Q.09.12 0 1 Q-.09.12-.78 0 Q-.09-.12 0-1"/>
 <path id="pine" fill="#081922" d="M0-84l-8 27 5-2-9 19 5-2-10 19 8-3-12 22 18-5V5h5V-9l18 6L9-26l8 3L7-42l6 2-10-19 6 3Z"/>
 <pattern id="hatch" width="4" height="4" patternUnits="userSpaceOnUse" patternTransform="rotate(35)"><path d="M0 0V4" stroke="#e8cb8e" stroke-width="1"/></pattern>
</defs>
<g mask="url(#fade)">
<ellipse cx="392" cy="326" rx="388" ry="324" fill="url(#mist)"/>
${series(170,()=>`<circle cx="${integer(760)}" cy="${integer(405)+8}" r="${[.55,.8,1,1.35][integer(4)]}" opacity=".${integer(7)+2}" fill="#f4ddac"/>`)}
<g stroke="#bfdac4" stroke-width=".6" opacity=".65">
 <path d="M34 293 83 246 127 265 183 205M559 118 628 104 679 55 708 122 737 96M97 376l47-42 8-40"/>
 <path d="m97 94 49-28m-92 68 44-25m547 91 55-31m-87 40 26-14"/>
</g>
${[[83,246,6],[127,265,4],[183,205,7],[628,104,6],[679,55,10],[708,122,5],[737,96,6],[97,376,4],[144,334,6],[555,56,5],[211,81,8],[94,186,8],[646,241,8],[565,357,9]].map(a=>star(...a)).join('')}
<circle cx="154" cy="137" r="66" fill="url(#lamp)" opacity=".43"/>
<path d="M167 107a33 33 0 1 0 19 47 30 30 0 0 1-19-47Z" fill="#f6dba2"/>
${star(179,132,9)}
<g transform="translate(392 252)">
 <g stroke="#d5ba84" stroke-width=".85">
  <circle r="207" opacity=".68"/><circle r="200" opacity=".4"/><circle r="183" opacity=".66"/>
  <circle r="174" stroke-dasharray="1 6" stroke-width="2" opacity=".8"/>
  <circle r="145" opacity=".35"/>
  ${series(120,i=>`<path transform="rotate(${i*3})" d="M0 -199v${i%5===0?14:6}" opacity="${i%5===0?'.86':'.42'}"/>`)}
  ${series(8,i=>`<g transform="rotate(${i*45})"><path d="m0-222 6 17-6 12-6-12Z" fill="#123a43"/><circle cy="-206" r="2" fill="#ebcf90"/></g>`)}
  <g opacity=".58"><ellipse rx="258" ry="82" transform="rotate(-32)"/><ellipse rx="242" ry="96" transform="rotate(26)" stroke-dasharray="3 7"/></g>
  <path opacity=".45" d="M-177 0H177M0-187V180M-130-130 130 130M-130 130 130-130" stroke-dasharray="2 5"/>
  <path d="M-10-165 0-236 10-165 0-183Z" fill="url(#gold)"/>
  <path d="m-228 0 70-8-16 8 16 8zm456 0-70-8 16 8-16 8Z" fill="url(#gold)"/>
 </g>
 ${star(0,-185,16)}${star(-162,-75,9)}${star(147,94,11)}
 <g transform="rotate(-10)" stroke="url(#gold)" stroke-linejoin="round" stroke-width="2">
  <path fill="url(#jade)" d="M0-150 130-75V75L0 150-130 75V-75Z"/>
  <path d="m-130-75 130-75v54Z" fill="#74cabb"/>
  <path d="m0-150 130 75L0-96Z" fill="#2d8c86"/>
  <path d="M130-75 94 54 130 75Z" fill="#154454"/>
  <path d="M-130-75-94 54-130 75Z" fill="#237378"/>
  <path d="M-130-75 0-96-94 54Z" fill="url(#jade)"/>
  <path d="M130-75 0-96 94 54Z" fill="url(#night)"/>
  <path d="M0 150-130 75-94 54Z" fill="#0a283c"/>
  <path d="M0 150 130 75 94 54Z" fill="#19565c"/>
  <path d="M0 150-94 54H94Z" fill="#0e3740"/>
  <path d="M0-96 94 54H-94Z" fill="url(#night)"/>
  <path d="m-130-75 130-75v54ZM0 150-130 75-94 54ZM130-75 0-96 94 54Z" fill="url(#hatch)" opacity=".26" stroke="none"/>
  <path d="M0-80 79 46H-79Z" stroke="#f9d694" stroke-width="1"/>
  <path d="m0-70 68 110h-136ZM-123-69-11-89-92 40Zm246 0L11-89 92 40ZM0 139l-78-79H78Z" stroke="#f9d694" opacity=".6" stroke-width=".9"/>
  <path d="M0-150 130-75V75L0 150-130 75V-75Z" stroke-width="3.6"/>
  <g fill="#ffdf9d" stroke="#ffedc3" stroke-width=".5" font-family="Georgia,serif" font-weight="bold" text-anchor="middle">
    <text y="29" font-size="63">20</text>
    <text x="-73" y="-33" font-size="34" transform="rotate(-31 -73 -33)">8</text>
    <text x="73" y="-33" font-size="33" transform="rotate(30 73 -33)">14</text>
    <text y="95" font-size="31" transform="rotate(180 0 83)">2</text>
  </g>
  ${star(0,-44,10)}
  ${[[0,-150],[0,-96],[94,54],[-94,54],[0,150],[130,-75],[-130,-75],[130,75],[-130,75]].map(([x,y])=>`<circle cx="${x}" cy="${y}" r="3.7" stroke-width="1.2" fill="#173f43" stroke="#ffda90"/>`).join('')}
 </g>
 <circle cx="-141" cy="-52" r="35" fill="url(#lamp)"/>${star(-141,-52,19)}${star(104,37,12)}
</g>
<path d="M0 356 117 395 163 375 230 411 259 406 334 439 398 433 456 440 564 394 601 403 640 374 780 368V459H0Z" fill="#22515a"/>
<path d="M0 405 83 375 149 404 176 396 242 424 269 420 341 451H0ZM780 375 688 392 629 385 580 410 545 409 480 442 434 452H780Z" fill="#112f3b"/>
<path d="M0 452H780V600H0Z" fill="url(#water)"/>
<path d="M172 451H638" stroke="#b7c5a4"/>
${waves}
<path d="M0 364 98 401 143 415 195 425 253 450 237 454 304 480 234 481 191 520 96 535 0 522Z" fill="#0b2531"/>
<path d="M555 449 604 426 617 408 655 399 695 393 747 354 780 367V493L685 479 602 478 618 466 520 458Z" fill="#091e2a"/>
<path d="m518 458 41-9 45-23 13-18 52-10-38 15-7 17-28 16-9 13m-7-4 29-11 32-24m-2 23 24-20-6 14" stroke="#56918a" stroke-width="1.2"/>
<g transform="translate(658 403)">
 <circle cy="-81" r="41" fill="url(#lamp)"/>
 <path d="m-7-81-138-23 10 11 128 17Z" fill="#f8d98c" opacity=".22"/>
 <path d="M-15 0-8-71H8L17 0Z" fill="#aab394" stroke="#0a202c" stroke-width="2"/>
 <path d="M-2-71 7-71 15 0H0ZM-12-51 10-45 11-33-13-39ZM-14-21 13-15 15-4-15-10Z" fill="#1c4045"/>
 <path d="M-12-71h24v-5h-24ZM-12-88 0-98 12-88ZM0-93v-12" stroke="#071c29" stroke-width="3" fill="#081e27"/>
 <rect x="-7" y="-87" width="14" height="11" fill="#ffe8a2" stroke="#554d33"/>
 <path d="M-36 1V-15L-24-24-13-14V0Z" fill="#0b2028"/><path d="M-29-11v6m5-6v6m20-53v5m0 23v5" stroke="#ffda8d" stroke-width="2"/>
</g>
<g fill="#091b26"><path d="m299 492 65 1-9 6h-46Z"/><path d="M331 490v-43l-24 43Zm3-4v-32l19 35Z"/></g>
<path d="M332 492v-50m0 2-13 3 13 2" stroke="#13232b" stroke-width="1.5"/>
${trees(40,396,167,61,24)}${trees(691,399,105,-36,17)}
<path d="m0 436 102-9 88 21 9 35 58 9 37 26 38 17-12 14 95 51H0Zm780-23-77 3-31 57-128 47-39 18-69 62h344Z" fill="#081922"/>
${trees(4,452,194,58,19)}${trees(573,526,201,-65,25)}
<path d="M23 471 140 487 156 505 236 511 258 529 223 518 275 557M770 496 688 503 650 528 582 536 513 576 575 556" stroke="#244049" stroke-width="2"/>
</g></svg>`
}

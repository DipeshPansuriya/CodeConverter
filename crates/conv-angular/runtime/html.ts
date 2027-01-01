// What Angular lets through an [innerHTML] binding, written after its sanitizer
// (MIT). Anything not named here is dropped; text is kept, scripts are not.
import { sanitizeUrl } from './sanitize';

const set = (words: string) => new Set(words.split(','));
const TAGS = set(
  'area,br,col,hr,img,wbr,colgroup,dd,dt,li,p,tbody,td,tfoot,th,thead,tr,rp,rt,' +
    'address,article,aside,blockquote,caption,center,del,details,dialog,dir,div,dl,figure,figcaption,footer,h1,h2,h3,h4,h5,h6,header,hgroup,ins,main,map,menu,nav,ol,pre,section,summary,table,ul,' +
    'a,abbr,acronym,audio,picture,b,bdi,bdo,big,cite,code,dfn,em,font,i,kbd,label,mark,q,ruby,s,samp,small,source,span,strike,strong,sub,sup,time,track,tt,u,var,video',
);
const SKIPPED = set('script,style,template');
const URLS = set('background,cite,href,itemtype,longdesc,poster,src,xlink:href');
const ATTRIBUTES = set(
  'abbr,accesskey,align,alt,autoplay,axis,bgcolor,border,cellpadding,cellspacing,class,clear,color,cols,colspan,compact,controls,coords,datetime,dir,download,face,headers,height,hidden,hreflang,hspace,ismap,itemscope,itemprop,kind,label,lang,language,loop,media,muted,nohref,nowrap,open,preload,rel,rev,role,rows,rowspan,rules,scope,scrolling,shape,size,sizes,span,srclang,srcset,start,summary,tabindex,target,title,translate,type,usemap,valign,value,vspace,width,' +
    'aria-activedescendant,aria-atomic,aria-autocomplete,aria-busy,aria-checked,aria-colcount,aria-colindex,aria-colspan,aria-controls,aria-current,aria-describedby,aria-details,aria-disabled,aria-dropeffect,aria-errormessage,aria-expanded,aria-flowto,aria-grabbed,aria-haspopup,aria-hidden,aria-invalid,aria-keyshortcuts,aria-label,aria-labelledby,aria-level,aria-live,aria-modal,aria-multiline,aria-multiselectable,aria-orientation,aria-owns,aria-placeholder,aria-posinset,aria-pressed,aria-readonly,aria-relevant,aria-required,aria-roledescription,aria-rowcount,aria-rowindex,aria-rowspan,aria-selected,aria-setsize,aria-sort,aria-valuemax,aria-valuemin,aria-valuenow,aria-valuetext',
);
const VOID = set('area,br,col,hr,img,wbr,source,track');

const escape = (text: string, quote: boolean) =>
  text
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(quote ? /"/g : /(?!)/g, '&quot;');

// Read through the prototypes: an `<input name="nodeName">` in a form cannot
// stand in for the property of that name.
function read<T>(node: Node, from: object, name: string): T {
  return Object.getOwnPropertyDescriptor(from, name)!.get!.call(node) as T;
}

/** A link that opens another window never gets this one with it, as in Angular. */
function rel(element: Element, attributes: Map<string, string>): void {
  const target = attributes.get('target');
  const tag = read<string>(element, Node.prototype, 'nodeName').toLowerCase();
  if ((tag !== 'a' && tag !== 'area') || !target || target.toLowerCase() === '_self') return;
  const words = (attributes.get('rel') ?? '').split(/\s+/).filter((w) => w && !/^(opener|noopener)$/i.test(w));
  attributes.set('rel', [...words, 'noopener'].join(' '));
}

function once(html: string): string {
  // An inert document: nothing in it loads or runs.
  const body = document.implementation.createHTMLDocument('inert').body;
  body.innerHTML = `<body><remove></remove>${html}`;
  let out = '';
  const walk = (node: Node, depth: number): void => {
    if (depth > 200) return;
    const type = read<number>(node, Node.prototype, 'nodeType');
    if (type === 3) {
      out += escape(read<string | null>(node, Node.prototype, 'nodeValue') ?? '', false);
      return;
    }
    if (type !== 1) return;
    const element = node as Element;
    const tag = read<string>(element, Node.prototype, 'nodeName').toLowerCase();
    if (SKIPPED.has(tag)) return;
    const kept = TAGS.has(tag) && read(element, Element.prototype, 'namespaceURI') === 'http://www.w3.org/1999/xhtml';
    if (kept) {
      out += `<${tag}`;
      const attributes = new Map<string, string>();
      for (const { name, value } of Array.from(read<NamedNodeMap>(element, Element.prototype, 'attributes'))) {
        const key = name.toLowerCase();
        if (!ATTRIBUTES.has(key) && !URLS.has(key)) continue;
        let safe = value;
        if (URLS.has(key)) safe = sanitizeUrl(value);
        else if (key === 'srcset') {
          // Rewritten only where a part is refused: a data: address holds commas of its own.
          const parts = value.split(',').map((one) => one.trim());
          if (parts.some((one) => sanitizeUrl(one) !== one)) safe = parts.map(sanitizeUrl).join(', ');
        }
        attributes.set(key, safe);
      }
      rel(element, attributes);
      for (const [key, value] of attributes) out += ` ${key}="${escape(value, true)}"`;
      out += '>';
    }
    read<NodeList>(element, Node.prototype, 'childNodes').forEach((child) => walk(child, depth + 1));
    if (kept && !VOID.has(tag)) out += `</${tag}>`;
  };
  read<NodeList>(body, Node.prototype, 'childNodes').forEach((child) => walk(child, 0));
  return out;
}

/** What fails to be cleaned shows nothing; it never stops the app. */
export function sanitizeHtml(html: string): string {
  try {
    return stable(html);
  } catch (error) {
    console.error('Markup that could not be cleaned was left out', error);
    return '';
  }
}

function stable(html: string): string {
  let clean = once(html);
  // Markup that changes when it is read again is how a sanitizer is passed by.
  for (let i = 0; i < 4; i++) {
    const again = once(clean);
    if (again === clean) return clean;
    clean = again;
  }
  return '';
}

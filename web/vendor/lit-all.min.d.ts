// Types of lit-all.min.js, the single-file build of Lit 3.3.3 from Lit's own
// repository (https://github.com/lit/dist, tag v3.3.3). They come from the `lit`
// package, a devDependency for types only; tsc finds this file beside the bundle
// that js/base/lit.js imports. Each name below is one the bundle exports, so a
// name it lacks fails the type check instead of the page.
//
// Left out on purpose, so using them fails the type check:
// - styleMap writes a `style` attribute on the first render, which the website's
//   Content-Security-Policy blocks (bind `.style=${…}` or use a class instead);
// - unsafeHTML and unsafeSVG put text into the page as markup.

export {
  CSSResult, LitElement, ReactiveElement, adoptStyles, css, defaultConverter, getCompatibleStyle, html, isServer,
  mathml, noChange, notEqual, nothing, render, supportsAdoptingStyleSheets, svg, unsafeCSS,
} from 'lit';
export type {
  CSSResultGroup, ChildPart, ElementPart, PropertyDeclaration, PropertyDeclarations, PropertyValueMap, PropertyValues, ReactiveController,
  ReactiveControllerHost, RenderOptions, SVGTemplateResult, TemplateResult,
} from 'lit';
export { Directive, PartType, directive } from 'lit/directive.js';
export type { DirectiveResult, PartInfo } from 'lit/directive.js';
export { AsyncDirective } from 'lit/async-directive.js';
export {
  TemplateResultType, clearPart, getCommittedValue, getDirectiveClass, insertPart, isCompiledTemplateResult,
  isDirectiveResult, isPrimitive, isSingleExpression, isTemplateResult, removePart, setChildPartValue,
  setCommittedValue,
} from 'lit/directive-helpers.js';
export { asyncAppend } from 'lit/directives/async-append.js';
export { AsyncReplaceDirective, asyncReplace } from 'lit/directives/async-replace.js';
export { cache } from 'lit/directives/cache.js';
export { choose } from 'lit/directives/choose.js';
export { classMap } from 'lit/directives/class-map.js';
export { guard } from 'lit/directives/guard.js';
export { ifDefined } from 'lit/directives/if-defined.js';
export { join } from 'lit/directives/join.js';
export { keyed } from 'lit/directives/keyed.js';
export { live } from 'lit/directives/live.js';
export { map } from 'lit/directives/map.js';
export { range } from 'lit/directives/range.js';
export { createRef, ref } from 'lit/directives/ref.js';
export type { Ref } from 'lit/directives/ref.js';
export { repeat } from 'lit/directives/repeat.js';
export { templateContent } from 'lit/directives/template-content.js';
export { UntilDirective, until } from 'lit/directives/until.js';
export { when } from 'lit/directives/when.js';
export {
  html as staticHtml, literal, svg as staticSvg, unsafeStatic, withStatic,
} from 'lit/static-html.js';

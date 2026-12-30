# elasticmessage.com

Static protocol reference. Serve only the public directory. The homepage and examples are in public/index.html and public/site.js. The site makes no runtime requests to the broker or external services.

After changing the specification, schema or behavior vectors, regenerate the reference pages from this directory with Node 22 or later and zip installed.

```sh
npm ci --ignore-scripts
npm run build
python3 -m http.server 8080 --bind 127.0.0.1 --directory public
```

The generator reads trusted repository Markdown. Review generated HTML before publishing. Check that the GitHub repository and main branch are public before launch: many links lead there.

## Hosting

Any host for static files will do: publish `public`, no build step. `public/_headers` sets security headers on Cloudflare Pages, which fits because the domain is already managed at Cloudflare; another host needs the same headers in its own way. `404.html` is needed there too, or every wrong address shows the homepage.

## Publication checks

Run the build in a clean checkout and publish only the checked `public/` directory. The generator checks filenames against the list in `generate.mjs`. Review the contents of the listed files too, including generated reports, downloads, and examples. Anything committed to this public repository is already public, even outside the website.

`public/llms.txt` is an index for programs that read websites. The build makes it from `llms.md` and the list of pages. When something new works, or stops working, change `llms.md` too.

The sitemap and canonical links use the extensionless URLs served by Cloudflare Pages. The crawler policy welcomes indexing of public documentation. Keep private material out of the repository and hosting project entirely.

## Preview image

`public/preview.png` is what a shared link shows. After changing `preview.html`, open it at 1200 × 630 pixels and save a screenshot there. The build does not draw it, but stops if `preview.html` has changed since. After making the picture, run `shasum -a 256 preview.html | cut -d' ' -f1 > preview.sha256`.

## Security checks

Use relative links, fragments or HTTPS in reference Markdown. The generator checks links and images before rewriting repository paths and permits only line breaks as raw HTML. Keep styles in `public/site.css` so the homepage, reference pages and error page work with `style-src 'self'`.

After a deployment, check the HTTP redirect and inspect the HTTPS headers on both the homepage and `/message.schema.json`. The schema must remain readable across origins. HSTS covers the current host for one year. Check the private reporting link and renew the expiry in `public/.well-known/security.txt` before it expires.

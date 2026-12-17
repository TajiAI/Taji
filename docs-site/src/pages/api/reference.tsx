import { useEffect, useRef } from 'react';
import Head from '@docusaurus/Head';
import useBaseUrl from '@docusaurus/useBaseUrl';
import useBrokenLinks from '@docusaurus/useBrokenLinks';
import useDocusaurusContext from '@docusaurus/useDocusaurusContext';
import Layout from '@theme/Layout';
import '@site/src/css/scalar.css';

type Scalar = { createApiReference: (el: HTMLElement, config: object) => { destroy: () => void } };

// Scalar's standalone bundle, served from this site by `staticDirectories`, renders the wire's OpenAPI document.
// The test button and API client stay hidden: a page on this site cannot reach a Taji on your machine.
export default function ApiReference() {
  const ref = useRef<HTMLDivElement>(null);
  const brokenLinks = useBrokenLinks();
  const { siteConfig } = useDocusaurusContext();
  for (const anchor of siteConfig.customFields?.areaAnchors as string[]) brokenLinks.collectAnchor(anchor);
  const bundle = useBaseUrl('/standalone.js');
  const url = useBaseUrl('/wire.json');
  useEffect(() => {
    let reference: { destroy: () => void } | undefined;
    let disposed = false;
    const script = document.createElement('script');
    script.src = bundle;
    script.onload = () => {
      const scalar = (window as unknown as { Scalar?: Scalar }).Scalar;
      if (disposed || !scalar || !ref.current) return;
      reference = scalar.createApiReference(ref.current, {
        url,
        theme: 'none',
        forceDarkModeState: 'dark',
        hideDarkModeToggle: true,
        withDefaultFonts: false,
        telemetry: false,
        agent: { disabled: true },
        showDeveloperTools: 'never',
        hideTestRequestButton: true,
        hideClientButton: true,
        documentDownloadType: 'json',
        defaultHttpClient: { targetKey: 'shell', clientKey: 'curl' },
      });
    };
    document.head.appendChild(script);
    return () => {
      disposed = true;
      reference?.destroy();
      script.remove();
    };
  }, [bundle, url]);
  return (
    <Layout>
      <Head>
        <title>API reference | Taji</title>
        <meta name="description" content="Every route of Taji's local API, from the OpenAPI document the kernel serves." />
      </Head>
      <div ref={ref}>
        <p className="container margin-vert--lg">
          Loading every route of the wire. The OpenAPI document itself: <a href={url}>wire.json</a>.
        </p>
      </div>
    </Layout>
  );
}

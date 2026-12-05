import Head from '@docusaurus/Head';
import useDocusaurusContext from '@docusaurus/useDocusaurusContext';
import { useLocation } from '@docusaurus/router';
import MDXComponents from '@theme-original/MDXComponents';
import PageActions from '@site/src/components/PageActions';

const Heading = MDXComponents.h1;

function H1(props: Record<string, unknown>) {
  const { siteConfig } = useDocusaurusContext();
  const twin = `${siteConfig.url}${useLocation().pathname.replace(/\/$/, '')}.md`;
  return (
    <>
      <Head>
        <link rel="alternate" type="text/markdown" href={twin} />
      </Head>
      <Heading {...props} />
      <PageActions />
    </>
  );
}

export default { ...MDXComponents, h1: H1 };

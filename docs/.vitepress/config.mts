import { defineConfig } from 'vitepress'

export default defineConfig({
  title: 'Laravel Archipelago',
  // GitHub Pages serves the site under the repository's name
  base: '/laravel-rust-archipelago/',
  description: 'Des applications Laravel Rust en microservices : appels signés, événements fiables, copies en lecture seule.',
  lang: 'fr-FR',
  cleanUrls: true,
  themeConfig: {
    search: {
      provider: 'local',
      // a section matches only when it holds every word typed
      options: { miniSearch: { searchOptions: { combineWith: 'AND' } } },
    },
  },
  // fr and en are peers, with no root locale: the language switch maps /fr/x to /en/x
  locales: {
    fr: {
      label: 'Français',
      lang: 'fr-FR',
      link: '/fr/',
      description: 'Des applications Laravel Rust en microservices : appels signés, événements fiables, copies en lecture seule.',
      themeConfig: {
        outline: { level: [2, 4], label: 'Sur cette page' },
        docFooter: { prev: 'Page précédente', next: 'Page suivante' },
        sidebarMenuLabel: 'Menu',
        returnToTopLabel: 'Retour en haut',
        darkModeSwitchLabel: 'Thème',
        langMenuLabel: 'Changer de langue',
        nav: [
          { text: 'Appels', link: '/fr/talk/calls' },
          { text: 'Événements', link: '/fr/talk/events' },
          { text: 'Copies', link: '/fr/talk/copies' },
          { text: 'Référence', link: '/fr/reference/configuration' },
        ],
        sidebar: [
          {
            text: 'Démarrer',
            items: [
              { text: 'Introduction', link: '/fr/getting-started/introduction' },
              { text: 'Installation', link: '/fr/getting-started/installation' },
              { text: 'Configuration', link: '/fr/getting-started/configuration' },
            ],
          },
          {
            text: 'Concepts',
            items: [
              { text: 'Appels', link: '/fr/talk/calls' },
              { text: 'Événements', link: '/fr/talk/events' },
              { text: 'Copies', link: '/fr/talk/copies' },
              { text: 'Pilotes', link: '/fr/extend/driver' },
            ],
          },
          {
            text: 'Cas d’usage',
            items: [
              { text: 'Authentifier à l’entrée', link: '/fr/use-cases/authentication' },
              { text: 'Contrôler l’accès par rôle', link: '/fr/use-cases/access-control' },
              { text: 'Accueillir un nouvel inscrit', link: '/fr/use-cases/welcome' },
            ],
          },
          {
            text: 'Référence',
            items: [
              { text: 'Configuration', link: '/fr/reference/configuration' },
              { text: 'Appels en HTTP', link: '/fr/reference/rpc-http' },
              { text: 'Flux d’événements Redis', link: '/fr/reference/stream-redis' },
              { text: 'Commandes', link: '/fr/reference/commands' },
            ],
          },
        ],
      },
    },
    en: {
      label: 'English',
      lang: 'en-US',
      link: '/en/',
      description: 'Laravel Rust applications as microservices: signed calls, reliable events, read-only copies.',
      themeConfig: {
        outline: { level: [2, 4], label: 'On this page' },
        nav: [
          { text: 'Calls', link: '/en/talk/calls' },
          { text: 'Events', link: '/en/talk/events' },
          { text: 'Copies', link: '/en/talk/copies' },
          { text: 'Reference', link: '/en/reference/configuration' },
        ],
        sidebar: [
          {
            text: 'Getting started',
            items: [
              { text: 'Introduction', link: '/en/getting-started/introduction' },
              { text: 'Installation', link: '/en/getting-started/installation' },
              { text: 'Configuration', link: '/en/getting-started/configuration' },
            ],
          },
          {
            text: 'Concepts',
            items: [
              { text: 'Calls', link: '/en/talk/calls' },
              { text: 'Events', link: '/en/talk/events' },
              { text: 'Copies', link: '/en/talk/copies' },
              { text: 'Drivers', link: '/en/extend/driver' },
            ],
          },
          {
            text: 'Use cases',
            items: [
              { text: 'Authenticating at the entrance', link: '/en/use-cases/authentication' },
              { text: 'Controlling access by role', link: '/en/use-cases/access-control' },
              { text: 'Welcoming a new user', link: '/en/use-cases/welcome' },
            ],
          },
          {
            text: 'Reference',
            items: [
              { text: 'Configuration', link: '/en/reference/configuration' },
              { text: 'Calls over HTTP', link: '/en/reference/rpc-http' },
              { text: 'Redis event streams', link: '/en/reference/stream-redis' },
              { text: 'Commands', link: '/en/reference/commands' },
            ],
          },
        ],
      },
    },
  },
})

# Le site de Notitia

Le site public de Notitia : présenter l'app, inscrire à la bêta, dire ce qu'on fait des données, télécharger l'app (epic E12). Des pages statiques construites avec [Astro](https://astro.build) (licence MIT) : aucun JavaScript n'est envoyé au visiteur tant qu'une page n'en a pas besoin.

## Le lancer

Avec Node 24 ou plus récent, depuis `website/` :

```
npm install
npm run dev
```

Le site s'ouvre sur http://localhost:4321 et se recharge à chaque modification. `npm run build` le construit dans `dist/`, `npm run preview` montre ce résultat.

Astro envoie par défaut des statistiques d'usage de ses commandes : `npx astro telemetry disable` les coupe sur ta machine. La CI les coupe aussi.

## Les règles du site

- **La charte de l'app.** Couleurs, police, tailles et espacements viennent de `DESIGN.md`, recopiés en variables dans `src/styles/tokens.css`. Une page n'écrit jamais une couleur ou une taille en dur : elle prend la variable. Le thème clair ou sombre suit le réglage du visiteur.
- **Rien d'un autre site.** La police Schibsted Grotesk est servie par le site lui-même (`src/assets/fonts/`, avec sa licence OFL). Aucun traceur, aucune police ni script chargés ailleurs : pas de bandeau cookies.
- **Aucun secret.** Le code d'un site est lu par chaque visiteur : aucune clé d'API, même « cachée » dans une variable de build.
- **Accessible.** Contrastes AA de la charte, cibles de 48 px, un lien « Aller au contenu », lisible sur un téléphone de 360 px de large. Visé : 95 ou plus au score d'accessibilité de Lighthouse.
- **Écrit comme l'app.** On vouvoie, pas d'emoji ni de point d'exclamation, l'apostrophe typographique (’), et une espace insécable (`&nbsp;`) avant « : ; ! ? ».

## Ce qui va où

| Dossier | Ce qu'il contient |
| --- | --- |
| `src/pages/` | Une page par fichier : `index.astro` est l'accueil, `404.astro` la page introuvable |
| `src/layouts/Base.astro` | L'en-tête, le pied de page et les balises communes à toutes les pages |
| `src/styles/` | Les variables de la charte (`tokens.css`) et les styles communs (`global.css`) |
| `src/assets/fonts/` | La police, en WOFF2, et sa licence |
| `public/` | Les fichiers servis tels quels : l'icône de l'onglet et celle de l'écran d'accueil |

## La mise en ligne

Le workflow `.github/workflows/website.yml` construit le site à chaque PR qui touche `website/`, et le publie sur GitHub Pages à chaque fusion sur `main` : https://notitiaeip.github.io/Notitia/. Le jour où `notitia.fr` arrive sur le VPS de l'école, seule la destination du workflow change.

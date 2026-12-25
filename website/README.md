# Le site de Notitia

Le site public de Notitia : présenter l'app, inscrire à la bêta, dire ce qu'on fait des données, télécharger l'app (epic E12). Des pages statiques construites avec [Astro](https://astro.build) (licence MIT) : aucun JavaScript n'est envoyé au visiteur tant qu'une page n'en a pas besoin.

## Le lancer

Avec Node 24 ou plus récent, depuis `website/` :

```
npm install
npm run dev
```

Le site s'ouvre sur http://127.0.0.1:4321 et se recharge à chaque modification. `npm run build` le construit dans `dist/`, `npm run preview` montre ce résultat.

Astro envoie par défaut des statistiques d'usage de ses commandes : `npx astro telemetry disable` les coupe sur ta machine. La CI les coupe aussi.

## Les règles du site

- **Sa propre charte.** Couleurs, police et composition suivent [`DESIGN.md`](DESIGN.md), celui du site : le `DESIGN.md` de la racine est celui de l'app. Tout est en variables dans `src/styles/tokens.css` : une page n'écrit jamais une couleur ou une taille en dur. Le site s'ouvre en clair ; l'icône de l'en-tête le passe en sombre, et il s'en souvient.
- **Du JavaScript seulement quand une page en a besoin.** Chaque page en envoie quelques lignes pour le mode sombre (avant l'affichage, pour ne jamais montrer un éclair blanc à qui l'a choisi, et pour l'icône de l'en-tête), et 7 Ko compressés pour le mouvement des boutons et des sections : Motion (licence MIT), dans sa version qui confie les animations au navigateur. Deux pages en envoient plus. Télécharger : quelques lignes qui mettent en premier la carte de l'appareil du visiteur. L'accueil : la scène 3D, dont Three.js (licence MIT) ne se télécharge que quand elle arrive à l'écran, et seulement si le navigateur a WebGL et que le visiteur n'a pas demandé moins d'animations. Sans elles, les deux pages marchent pareil, avec une capture à la place de la scène.
- **Rien d'un autre site.** La police est celle du système, aucun fichier de police n'est servi. Aucun traceur, aucune police ni script chargés ailleurs : pas de bandeau cookies. Le formulaire de la bêta est un lien vers Tally (Belgique, réponses gardées dans l'UE), jamais intégré dans une page, en attendant de passer sur le VPS de l'école.
- **Aucun secret.** Le code d'un site est lu par chaque visiteur : aucune clé d'API, même « cachée » dans une variable de build.
- **Accessible.** Contrastes AA de la charte, cibles de 48 px, un lien « Aller au contenu », lisible sur un téléphone de 360 px de large. Visé : 95 ou plus au score d'accessibilité de Lighthouse.
- **Écrit comme l'app.** On vouvoie, pas d'emoji ni de point d'exclamation, l'apostrophe typographique (’), et une espace insécable (`&nbsp;`) avant « : ; ! ? ».

## Ce qui va où

| Dossier | Ce qu'il contient |
| --- | --- |
| `src/pages/` | Une page par fichier : `index.astro` l'accueil, `beta.astro` l'inscription à la bêta, `telecharger.astro` les téléchargements et l'aide à l'installation, `confidentialite.astro` ce que Notitia fait des données, la politique de confidentialité et les mentions légales, `404.astro` la page introuvable |
| `src/site.ts` | Ce qui change sans toucher aux pages : le lien du formulaire de la bêta, l'adresse de contact, la date où les inscriptions sont effacées, les liens de téléchargement, l'éditeur du site |
| `src/versions.ts` | La dernière version de chaque plateforme, lue dans les tags du repo quand le site se construit |
| `src/layouts/Base.astro` | L'en-tête, le pied de page et les balises communes à toutes les pages |
| `src/components/` | Les morceaux de page réutilisés : `Screen.astro` pour une capture de l'app, `Showcase.astro` pour la scène 3D de l'accueil, `SchemeToggle.astro` pour l'icône du mode sombre |
| `src/scripts/` | `motion.js` pour le mouvement des boutons et des sections ; la scène 3D : `showcase.js` la lance là où elle peut tourner, `scene.js` la fait avancer au défilement, `devices.js` dessine le portable et le téléphone |
| `src/scripts/studio.js` | Ce qu'une scène 3D partage avec une autre : la lumière, le chargement des captures, et la netteté qui baisse sur une machine lente |
| `src/styles/` | Les variables de la charte (`tokens.css`) et les styles communs (`global.css`) |
| `src/assets/screens/` | Les captures de l'app, en clair et en sombre |
| `scripts/screens.mjs` | Ce qui refait ces captures |
| `public/` | Les fichiers servis tels quels : l'icône de l'onglet et celle de l'écran d'accueil |

## Les captures de l'app

Ce sont de vraies captures, pas des maquettes : l'app Windows et Linux, dans son mode démo, sur des réunions d'exemple. Pour les refaire quand l'app change :

```
cd desktop && npx vite
cd website && npm run screens
```

Le script pilote Chrome sans fenêtre : il ouvre une réunion, puis les actions, en clair et en sombre, et remplace les fichiers de `src/assets/screens/`. Il prend aussi le panneau du compte rendu déroulé sur toute sa hauteur (`compte-rendu-panneau-*.webp`), que l'ordinateur 3D fait défiler dans sa fenêtre, et le même panneau aux proportions d'un téléphone (`telephone-*.webp`), l'écran du téléphone 3D en attendant une capture de l'app du téléphone. Il note dans `panes.json` où le panneau se trouve dans chaque écran et sa hauteur déroulée. Si Chrome n'est pas à sa place habituelle, donne son chemin dans `CHROME`.

## La mise en ligne

Le workflow `.github/workflows/website.yml` construit le site à chaque PR qui touche `website/`, et le publie sur GitHub Pages à chaque fusion sur `main` : https://notitiaeip.github.io/Notitia/. Il le republie aussi chaque matin, pour que la page Télécharger montre la version d'un tag sorti la veille (`android-v*`, `ios-v*`, `desktop-v*`). Le jour où `notitia.fr` arrive sur le VPS de l'école, seule la destination du workflow change.

## Publier un téléchargement

Le jour où une version sort, mets son lien dans `downloads`, dans `src/site.ts` : la carte de son système passe de « Bientôt » à un bouton « Télécharger ». Pour Android et iPhone, c'est le lien du test fermé du Play Store et celui de TestFlight ; pour Windows et Linux, celui de la release GitHub qui porte les installeurs.

## La politique de confidentialité

`https://notitiaeip.github.io/Notitia/confidentialite/` est l'adresse à déclarer dans les deux stores (T-99). Elle ne dit que ce que l'app fait vraiment : si l'app change ce qu'elle garde, demande ou envoie, la page change dans la même PR, avec sa date de mise à jour (`policyUpdated`, dans `src/site.ts`). Quand le site passe sur `notitia.fr`, l'adresse déclarée dans les stores change avec lui.

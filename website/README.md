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
- **Rien d'un autre site.** La police est celle du système, aucun fichier de police n'est servi. Aucun traceur, aucune police ni script chargés ailleurs : pas de bandeau cookies. Le formulaire de la bêta est dans le site : il n'écrit à un autre serveur que quand le visiteur l'envoie.
- **Aucun secret.** Le code d'un site est lu par chaque visiteur : aucune clé d'API, même « cachée » dans une variable de build.
- **Accessible.** Contrastes AA de la charte, cibles de 48 px, un lien « Aller au contenu », lisible sur un téléphone de 360 px de large. Visé : 95 ou plus au score d'accessibilité de Lighthouse.
- **Écrit comme l'app.** On vouvoie, pas d'emoji ni de point d'exclamation, l'apostrophe typographique (’), et une espace insécable (`&nbsp;`) avant « : ; ! ? ».

## Ce qui va où

| Dossier | Ce qu'il contient |
| --- | --- |
| `src/pages/` | Une page par fichier : `index.astro` l'accueil, `beta.astro` l'inscription à la bêta, `telecharger.astro` les téléchargements et l'aide à l'installation, `confidentialite.astro` ce que Notitia fait des données, la politique de confidentialité et les mentions légales, `404.astro` la page introuvable |
| `src/beta/` | Le formulaire de la bêta, sans son dessin : `signup.ts` lit et vérifie les réponses, `email.ts` écrit l'e-mail que l'équipe reçoit, `beta.test.ts` les teste |
| `src/site.ts` | Ce qui change sans toucher aux pages : l'adresse où le formulaire de la bêta envoie ses réponses, l'adresse de contact, la date où les inscriptions sont effacées, les liens de téléchargement, l'éditeur du site |
| `src/versions.ts` | La dernière version de chaque plateforme, lue dans les tags du repo quand le site se construit |
| `src/layouts/Base.astro` | L'en-tête, le pied de page et les balises communes à toutes les pages |
| `src/components/` | Les morceaux de page réutilisés : `Screen.astro` pour une capture de l'app, `Showcase.astro` pour la scène 3D de l'accueil, `SchemeToggle.astro` pour l'icône du mode sombre, `BetaForm.astro` pour le formulaire de la bêta |
| `src/scripts/` | `motion.js` pour le mouvement des boutons et des sections ; la scène 3D : `showcase.js` la lance là où elle peut tourner, `scene.js` la fait avancer au défilement, `devices.js` dessine le portable et le téléphone |
| `src/scripts/studio.js` | Ce qu'une scène 3D partage avec une autre : la lumière, le chargement des captures, et la netteté qui baisse sur une machine lente |
| `src/styles/` | Les variables de la charte (`tokens.css`) et les styles communs (`global.css`) |
| `src/assets/screens/` | Les captures de l'app, en clair et en sombre |
| `scripts/screens.mjs` | Ce qui refait ces captures |
| `scripts/beta-relay.mjs` | Ce qui reçoit le formulaire de la bêta pendant `npm run dev`, à la place du futur service d'envoi |
| `public/` | Les fichiers servis tels quels : l'icône de l'onglet et celle de l'écran d'accueil |

## Les captures de l'app

Ce sont de vraies captures, pas des maquettes : l'app Windows et Linux, dans son mode démo, sur des réunions d'exemple. Pour les refaire quand l'app change :

```
cd desktop && npx vite
cd website && npm run screens
```

Le script pilote Chrome sans fenêtre : il ouvre une réunion, puis les actions, en clair et en sombre, et remplace les fichiers de `src/assets/screens/`. Il prend aussi le panneau du compte rendu déroulé sur toute sa hauteur (`compte-rendu-panneau-*.webp`), que l'ordinateur 3D fait défiler dans sa fenêtre, et le même panneau aux proportions d'un téléphone (`telephone-*.webp`), l'écran du téléphone 3D en attendant une capture de l'app du téléphone. Il note dans `panes.json` où le panneau se trouve dans chaque écran et sa hauteur déroulée. Si Chrome n'est pas à sa place habituelle, donne son chemin dans `CHROME`.

## Le formulaire de la bêta

Un site statique ne peut pas envoyer d'e-mail sans montrer sa clé à tout le monde. Le formulaire envoie donc ses réponses à un service, qui garde la clé et écrit à l'équipe. **Ce service n'existe pas encore :** il viendra avec le nom de domaine.

- **En local,** `npm run dev` montre le formulaire en entier. Les réponses restent sur ta machine, et http://127.0.0.1:4321/_beta affiche l'e-mail que l'équipe recevrait (`/_beta?texte` pour sa version texte).
- **Sur le site publié,** la page donne l'adresse de contact à la place du formulaire, tant que `betaEndpoint` est vide dans `src/site.ts`.
- **Le jour où le service existe,** il reçoit un `POST` de formulaire, écarte ce que `isTrapped` signale, relit les réponses avec `readSignup` (jamais confiance au navigateur), envoie ce que rend `signupEmail` et répond 2xx. Mets alors son adresse dans `betaEndpoint`, et dis dans la page Confidentialité qui transporte ces e-mails.

`npm test` vérifie la lecture des réponses et l'e-mail.

## La mise en ligne

Le workflow `.github/workflows/website.yml` construit le site à chaque PR qui touche `website/`, et le publie sur GitHub Pages à chaque fusion sur `main` : https://notitiaeip.github.io/Notitia/. Il le republie aussi chaque matin, pour que la page Télécharger montre la version d'un tag sorti la veille (`android-v*`, `ios-v*`, `desktop-v*`). Le jour où `notitia.fr` arrive sur le VPS de l'école, seule la destination du workflow change.

## Les versions de l'accueil à comparer

Sept idées pour l'accueil, à montrer autour de soi avant d'en garder une : https://notitiaeip.github.io/Notitia/versions/ en donne la liste, une barre mène de l'une à l'autre (touches 0 à 8), et une page essaie des animations de boutons, de liens et de curseur. Rien n'y mène depuis le site, les moteurs de recherche ne les indexent pas, et rien n'y est enregistré ni envoyé : un avis se donne par message.

Elles sont provisoires et s'écartent de la charte par endroits. Une fois la définitive choisie, ce qu'elle apporte entre dans `DESIGN.md`, et le reste part : `src/pages/versions/`, `src/home-versions/`, le `<slot />` de `src/pages/index.astro`, `compared` dans `src/layouts/Base.astro` et les `dataset.fx` de `src/scripts/motion.js`.

Une huitième idée se juge seule, sans la barre ni la liste : https://notitiaeip.github.io/Notitia/versions/pastille/. La pastille d'enregistrement, en 3D, y va de scène en scène au défilement. Elle a son propre dessin et sert ses propres polices, dans `src/home-versions/pastille/` : elle ne prend rien à `Base.astro` ni à `tokens.css`. Son logo est provisoire, et ses prix sont une proposition que l'équipe n'a pas validée. Le reste (images, licences des polices) est dans le même dossier, à supprimer d'un bloc si elle n'est pas gardée.

## Publier un téléchargement

Le jour où une version sort, mets son lien dans `downloads`, dans `src/site.ts` : la carte de son système passe de « Bientôt » à un bouton « Télécharger ». Pour Android et iPhone, c'est le lien du test fermé du Play Store et celui de TestFlight ; pour Windows et Linux, celui de la release GitHub qui porte les installeurs.

## La politique de confidentialité

`https://notitiaeip.github.io/Notitia/confidentialite/` est l'adresse à déclarer dans les deux stores (T-99). Elle ne dit que ce que l'app fait vraiment : si l'app change ce qu'elle garde, demande ou envoie, la page change dans la même PR, avec sa date de mise à jour (`policyUpdated`, dans `src/site.ts`). Quand le site passe sur `notitia.fr`, l'adresse déclarée dans les stores change avec lui.

-- Les versions d'Epicube Hub peuvent venir des releases GitHub : le fichier reste alors sur GitHub.
ALTER TABLE hub_releases ADD COLUMN download_url TEXT;   -- NULL = fichier stocké sur ce serveur

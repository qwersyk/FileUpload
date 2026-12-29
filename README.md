<p><picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/fileupload-dark.png">
  <source media="(prefers-color-scheme: light)" srcset="assets/fileupload.png">
  <img src="assets/fileupload.png" alt="FileUpload — Share files, links and notes on your own server." width="100%">
</picture></p>

```sh
cp -n .env.example .env
docker compose up --build
```

[Sign in at localhost:3000](http://localhost:3000/login) as `admin` with the password shown in the terminal.

<p align="center">
  <a href="assets/library.png"><picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/library-dark.png">
    <source media="(prefers-color-scheme: light)" srcset="assets/library.png">
    <img src="assets/library.png" alt="My shares" width="49%"></picture></a>
  <a href="assets/share.png"><picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/share-dark.png">
    <source media="(prefers-color-scheme: light)" srcset="assets/share.png">
    <img src="assets/share.png" alt="A shared folder as seen by the recipient" width="49%"></picture></a>
</p>

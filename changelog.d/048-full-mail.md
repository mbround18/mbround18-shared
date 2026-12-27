### Added

- `mbr-mail` (048): `Message` takes a Reply-To, Cc, Bcc, another sender, attachments and inline pictures (`Attachment`), threading and other headers, over SMTP and Resend alike. A message that uses none of them is sent as before.

### Changed

- `mbr-mail` (048): the cap of 50 recipients, and the `mail.recipients` count, cover To, Cc and Bcc together.

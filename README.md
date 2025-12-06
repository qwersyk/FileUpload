# FileUpload

A modern web service for secure file sharing with temporary sessions and flexible access settings.

## 🚀 Key Features

- **🔐 Secure Authentication** - protected admin panel with password hashing
- **⏱️ Temporary Sessions** - create links with limited lifetime
- **🎯 Flexible Restrictions** - limits on file count, size, downloads
- **📱 QR Codes** - instant QR generation for quick access
- **🔒 PIN Protection** - additional session protection with PIN code
- **👤 Admin-only Mode** - private sessions for administrators only
- **📁 Multiple Types** - upload files, URLs, and text
- **🌓 Dark Theme** - automatic device theme detection
- **📊 Convenient Admin Panel** - manage all sessions and files
- **🎨 Minimalist Design** - modern, responsive interface
- **🐳 Docker-ready** - easy deployment via Docker

## 📦 Installation

### Using Docker (recommended)

1. Clone the repository:
```bash
git clone <repo-url>
cd FileUpload
```

2. Copy `.env.example` to `.env` and configure:
```bash
cp .env.example .env
nano .env
```

3. Run with Docker Compose:
```bash
docker-compose up -d
```

4. Open browser: `http://localhost:5000`

### Manual Installation

1. Clone the repository:
```bash
git clone <repo-url>
cd FileUpload
```

2. Create virtual environment:
```bash
python -m venv venv
source venv/bin/activate  # Linux/Mac
# or
venv\Scripts\activate  # Windows
```

3. Install dependencies:
```bash
pip install -r requirements.txt
```

4. Configure `.env`:
```bash
cp .env.example .env
nano .env
```

5. Run the application:
```bash
python app.py
```

6. Open browser: `http://localhost:5000`

## ⚙️ Configuration

Configure the following variables in `.env` file:

```env
ADMIN_USERNAME=admin          # Administrator username
ADMIN_PASSWORD=changeme       # Administrator password (MUST be changed!)
SECRET_KEY=your-secret-key    # Flask secret key (auto-generated)
DATABASE_URL=sqlite:///fileupload.db  # Database path
```

## 🎯 Usage

### Creating a Session

1. Log in to admin panel (`/login`)
2. Click "New Session"
3. Configure parameters:
   - **Name** - descriptive session name
   - **Custom Code** - your own short URL (optional)
   - **Expiration** - lifetime in hours
   - **PIN Code** - additional protection
   - **Max Files** - file count limit
   - **Max Size** - total size limit in MB
   - **Max Downloads** - download count limit
   - **Admin-only** - access for administrators only

### Uploading Files

1. Navigate to session link (`/{code}`)
2. Enter PIN code (if set)
3. Choose upload type:
   - **File** - drag-and-drop or select files
   - **URL** - paste a link
   - **Text** - paste text
4. Optionally set auto-deletion time
5. Click "Upload"

### Admin Panel Management

- **Copy Links** - quick URL copying
- **QR Codes** - QR generation for mobile devices
- **Enable/Disable Sessions** - temporary access control
- **Delete** - remove sessions or individual files
- **Statistics** - usage tracking

## 📁 Project Structure

```
FileUpload/
├── app.py                 # Main Flask application
├── requirements.txt       # Python dependencies
├── Dockerfile            # Docker image
├── docker-compose.yml    # Docker Compose configuration
├── .env.example          # Configuration example
├── .gitignore           # Git ignore file
├── README.md            # Documentation
├── templates/           # HTML templates
│   ├── base.html       # Base template
│   ├── index.html      # Main page
│   ├── login.html      # Login page
│   ├── admin.html      # Admin panel
│   └── upload.html     # Upload page
├── static/             # Static files
│   ├── css/
│   │   └── style.css   # Styles with dark theme
│   └── js/
│       ├── main.js     # Main JS
│       ├── admin.js    # Admin JS
│       └── upload.js   # Upload JS
└── uploads/            # Uploaded files folder
```

## 🔒 Security

- ✅ Password hashing with Werkzeug
- ✅ CSRF protection (Flask)
- ✅ Filename validation
- ✅ PIN codes for additional protection
- ✅ File size restrictions
- ✅ Isolated user sessions
- ✅ Automatic deletion of expired files

⚠️ **Important**: Be sure to change `ADMIN_PASSWORD` before deployment!

## 🛠️ Technologies

- **Backend**: Flask 3.0, SQLAlchemy, Flask-Login
- **Frontend**: Vanilla JavaScript, CSS3 with CSS Variables
- **Security**: Werkzeug, python-dotenv
- **Features**: QRCode, Cryptography
- **Database**: SQLite (easily replaceable with PostgreSQL/MySQL)
- **Deployment**: Docker, Docker Compose

## 📝 License

MIT License - free to use for any purpose.

## 🤝 Contributing

Pull requests and issue reports are welcome!

## 📧 Support

If you have questions or issues, please create an issue in the repository.

---

**FileUpload** - a simple and powerful tool for secure file sharing! 🚀

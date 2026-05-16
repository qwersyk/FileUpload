import os
import posixpath
import secrets
import string
import re
from html import escape as html_escape
from datetime import datetime, timedelta
from functools import wraps
from io import BytesIO
import mimetypes
import qrcode
import zipfile

from flask import Flask, render_template, request, redirect, url_for, flash, send_file, abort, jsonify, session as flask_session
from flask_sqlalchemy import SQLAlchemy
from flask_login import LoginManager, UserMixin, login_user, logout_user, login_required, current_user
from werkzeug.security import generate_password_hash, check_password_hash
from werkzeug.utils import secure_filename
from dotenv import load_dotenv

load_dotenv()

app = Flask(__name__)
app.config['SECRET_KEY'] = os.getenv('SECRET_KEY', secrets.token_hex(32))
app.config['SQLALCHEMY_DATABASE_URI'] = os.getenv('DATABASE_URL', 'sqlite:///app/fileupload.db')
app.config['SQLALCHEMY_TRACK_MODIFICATIONS'] = False
app.config['UPLOAD_FOLDER'] = 'uploads'
app.config['MAX_CONTENT_LENGTH'] = 500 * 1024 * 1024  # 500MB max
app.config['PERMANENT_SESSION_LIFETIME'] = timedelta(days=30)  # Session expires in 30 days

os.makedirs(app.config['UPLOAD_FOLDER'], exist_ok=True)

db = SQLAlchemy(app)
login_manager = LoginManager()
login_manager.init_app(app)
login_manager.login_view = 'login'


# Models
class User(UserMixin, db.Model):
    id = db.Column(db.Integer, primary_key=True)
    username = db.Column(db.String(80), unique=True, nullable=False)
    password_hash = db.Column(db.String(255), nullable=False)
    sessions = db.relationship('UploadSession', backref='creator', lazy=True, cascade='all, delete-orphan')


class UploadSession(db.Model):
    id = db.Column(db.Integer, primary_key=True)
    short_code = db.Column(db.String(10), unique=True, nullable=False)
    custom_name = db.Column(db.String(100))
    pin_code = db.Column(db.String(255), nullable=True)
    created_at = db.Column(db.DateTime, default=datetime.utcnow)
    expires_at = db.Column(db.DateTime, nullable=True)
    max_size_mb = db.Column(db.Integer, nullable=True)
    max_files = db.Column(db.Integer, nullable=True)
    max_downloads = db.Column(db.Integer, nullable=True)
    download_count = db.Column(db.Integer, default=0)
    current_size = db.Column(db.Integer, default=0)
    is_active = db.Column(db.Boolean, default=True)
    admin_only = db.Column(db.Boolean, default=False)
    allowed_file_types = db.Column(db.String(255), nullable=True)  # comma-separated: image,video,document,any
    user_id = db.Column(db.Integer, db.ForeignKey('user.id'), nullable=False)
    uploads = db.relationship('Upload', backref='session', lazy=True, cascade='all, delete-orphan')


class Upload(db.Model):
    id = db.Column(db.Integer, primary_key=True)
    session_id = db.Column(db.Integer, db.ForeignKey('upload_session.id'), nullable=False)
    upload_type = db.Column(db.String(20), nullable=False)  # file, url, text
    filename = db.Column(db.String(255), nullable=True)
    original_filename = db.Column(db.String(255), nullable=True)
    file_size = db.Column(db.Integer, default=0)
    content = db.Column(db.Text, nullable=True)  # for url/text
    uploaded_at = db.Column(db.DateTime, default=datetime.utcnow)
    expires_at = db.Column(db.DateTime, nullable=True)


@login_manager.user_loader
def load_user(user_id):
    return User.query.get(int(user_id))


def generate_short_code(length=4):
    """Generate random short code"""
    chars = string.ascii_letters + string.digits
    while True:
        code = ''.join(secrets.choice(chars) for _ in range(length))
        if not UploadSession.query.filter_by(short_code=code).first():
            return code


def check_session_validity(session):
    """Check if session is still valid"""
    if not session.is_active:
        return False, "Session is inactive"
    
    if session.expires_at and datetime.utcnow() > session.expires_at:
        return False, "Session has expired"
    
    if session.max_files and len(session.uploads) >= session.max_files:
        return False, "Maximum files limit reached"
    
    if session.max_downloads and session.download_count >= session.max_downloads:
        return False, "Maximum downloads limit reached"
    
    return True, None


def check_pin(session, pin):
    """Check if provided PIN is correct"""
    if not session.pin_code:
        return True
    return check_password_hash(session.pin_code, pin)


def verify_session_pin(upload_session, provided_pin=None):
    """Verify a session PIN from the provided value or stored session state."""
    # If no PIN required, access granted
    if not upload_session.pin_code:
        return True
    
    # Check if PIN is stored in Flask session
    session_key = f'pin_verified_{upload_session.short_code}'
    stored_pin = flask_session.get(session_key)
    
    # If stored PIN exists and is valid, access granted
    if stored_pin and check_password_hash(upload_session.pin_code, stored_pin):
        return True
    
    # If provided PIN is given and valid, store it and grant access
    if provided_pin and check_password_hash(upload_session.pin_code, provided_pin):
        flask_session[session_key] = provided_pin
        flask_session.permanent = True  # Make session persistent
        return True
    
    # Access denied
    return False


def sanitize_relative_path(path_value):
    """Normalize uploaded relative paths and strip traversal segments."""
    if not path_value:
        return None
    normalized = path_value.replace('\\', '/').lstrip('/')
    parts = [part for part in normalized.split('/') if part not in ('', '.', '..')]
    if not parts:
        return None
    return '/'.join(parts)


def is_previewable_file(filename):
    ext = filename.rsplit('.', 1)[1].lower() if filename and '.' in filename else ''
    return ext in {
        'jpg', 'jpeg', 'png', 'gif', 'webp', 'svg', 'bmp',
        'mp4', 'webm', 'mov', 'mkv',
        'pdf',
        'html', 'htm',
        'txt', 'md', 'csv', 'log'
    }


def is_html_file(filename):
    ext = filename.rsplit('.', 1)[1].lower() if filename and '.' in filename else ''
    return ext in {'html', 'htm'}


def get_html_open_path(upload):
    """Return the browser path used to render an HTML upload directly."""
    relative_path = sanitize_relative_path(upload.content)
    if relative_path:
        return relative_path
    return sanitize_relative_path(upload.original_filename)


def inject_base_href(html_content, base_href):
    html_content = re.sub(r'<base\b[^>]*>', '', html_content, flags=re.IGNORECASE)
    base_tag = f'<base href="{html_escape(base_href, quote=True)}">'
    lowered = html_content.lower()

    head_close_index = lowered.find('</head>')
    if head_close_index != -1:
        return f'{html_content[:head_close_index]}{base_tag}{html_content[head_close_index:]}'

    head_open_index = lowered.find('<head')
    if head_open_index != -1:
        head_end_index = html_content.find('>', head_open_index)
        if head_end_index != -1:
            insert_at = head_end_index + 1
            return f'{html_content[:insert_at]}{base_tag}{html_content[insert_at:]}'

    return f'<html><head>{base_tag}</head><body>{html_content}</body></html>'


# Routes
@app.route('/')
def index():
    if current_user.is_authenticated:
        return redirect(url_for('admin_dashboard'))
    return render_template('index.html')


@app.route('/login', methods=['GET', 'POST'])
def login():
    if current_user.is_authenticated:
        return redirect(url_for('admin_dashboard'))
    
    if request.method == 'POST':
        username = request.form.get('username')
        password = request.form.get('password')
        user = User.query.filter_by(username=username).first()
        
        if user and check_password_hash(user.password_hash, password):
            login_user(user)
            return redirect(url_for('admin_dashboard'))
        else:
            flash('Invalid credentials', 'error')
    
    return render_template('login.html')


@app.route('/logout')
@login_required
def logout():
    logout_user()
    return redirect(url_for('index'))


@app.route('/admin')
@login_required
def admin_dashboard():
    sessions = UploadSession.query.filter_by(user_id=current_user.id).order_by(UploadSession.created_at.desc()).all()
    return render_template('admin.html', sessions=sessions)


@app.route('/admin/session/create', methods=['POST'])
@login_required
def create_session():
    data = request.get_json()
    
    short_code = data.get('custom_code') or generate_short_code()
    
    # Check if custom code already exists
    if UploadSession.query.filter_by(short_code=short_code).first():
        return jsonify({'success': False, 'error': 'Code already exists'}), 400
    
    session = UploadSession(
        short_code=short_code,
        custom_name=data.get('custom_name'),
        user_id=current_user.id,
        max_size_mb=data.get('max_size_mb'),
        max_files=data.get('max_files'),
        max_downloads=data.get('max_downloads'),
        admin_only=data.get('admin_only', False),
        allowed_file_types=data.get('allowed_file_types', 'any')
    )
    
    # Set expiration
    if data.get('expires_hours'):
        session.expires_at = datetime.utcnow() + timedelta(hours=int(data['expires_hours']))
    
    # Set PIN
    if data.get('pin_code'):
        session.pin_code = generate_password_hash(data['pin_code'])
    
    db.session.add(session)
    db.session.commit()
    
    return jsonify({
        'success': True,
        'session': {
            'id': session.id,
            'short_code': session.short_code,
            'url': url_for('upload_page', code=session.short_code, _external=True)
        }
    })


@app.route('/admin/session/<int:session_id>/get', methods=['GET'])
@login_required
def get_session(session_id):
    session = UploadSession.query.get_or_404(session_id)
    if session.user_id != current_user.id:
        abort(403)
    
    # Calculate hours until expiration
    expires_hours = None
    if session.expires_at:
        delta = session.expires_at - datetime.utcnow()
        expires_hours = int(delta.total_seconds() / 3600)
        if expires_hours < 0:
            expires_hours = 0
    
    return jsonify({
        'success': True,
        'session': {
            'id': session.id,
            'short_code': session.short_code,
            'custom_name': session.custom_name,
            'max_size_mb': session.max_size_mb,
            'max_files': session.max_files,
            'max_downloads': session.max_downloads,
            'admin_only': session.admin_only,
            'allowed_file_types': session.allowed_file_types or 'any',
            'expires_hours': expires_hours,
            'has_pin': bool(session.pin_code)
        }
    })


@app.route('/admin/session/<int:session_id>/edit', methods=['POST'])
@login_required
def edit_session(session_id):
    session = UploadSession.query.get_or_404(session_id)
    if session.user_id != current_user.id:
        abort(403)
    
    data = request.get_json()
    
    # Update session properties
    if 'custom_name' in data:
        session.custom_name = data['custom_name'] if data['custom_name'] else None
    
    if 'max_size_mb' in data:
        session.max_size_mb = int(data['max_size_mb']) if data['max_size_mb'] else None
    
    if 'max_files' in data:
        session.max_files = int(data['max_files']) if data['max_files'] else None
    
    if 'max_downloads' in data:
        session.max_downloads = int(data['max_downloads']) if data['max_downloads'] else None
    
    if 'admin_only' in data:
        session.admin_only = bool(data['admin_only'])
    
    if 'allowed_file_types' in data:
        session.allowed_file_types = data['allowed_file_types']
    
    # Update expiration
    if 'expires_hours' in data:
        if data['expires_hours']:
            session.expires_at = datetime.utcnow() + timedelta(hours=int(data['expires_hours']))
        else:
            session.expires_at = None
    
    # Update PIN
    if 'pin_code' in data:
        if data['pin_code']:
            session.pin_code = generate_password_hash(data['pin_code'])
        # Note: We don't remove existing PIN if empty string is provided
        # This is intentional to prevent accidental PIN removal
    
    db.session.commit()
    
    return jsonify({
        'success': True,
        'session': {
            'id': session.id,
            'custom_name': session.custom_name,
            'max_size_mb': session.max_size_mb,
            'max_files': session.max_files,
            'max_downloads': session.max_downloads,
            'admin_only': session.admin_only,
            'allowed_file_types': session.allowed_file_types
        }
    })


@app.route('/admin/session/<int:session_id>/delete', methods=['POST'])
@login_required
def delete_session(session_id):
    session = UploadSession.query.get_or_404(session_id)
    if session.user_id != current_user.id:
        abort(403)
    
    # Delete all files
    for upload in session.uploads:
        if upload.upload_type == 'file' and upload.filename:
            filepath = os.path.join(app.config['UPLOAD_FOLDER'], upload.filename)
            if os.path.exists(filepath):
                os.remove(filepath)
    
    db.session.delete(session)
    db.session.commit()
    
    return jsonify({'success': True})


@app.route('/admin/session/<int:session_id>/toggle', methods=['POST'])
@login_required
def toggle_session(session_id):
    session = UploadSession.query.get_or_404(session_id)
    if session.user_id != current_user.id:
        abort(403)
    
    session.is_active = not session.is_active
    db.session.commit()
    
    return jsonify({'success': True, 'is_active': session.is_active})


@app.route('/admin/files')
@login_required
def admin_files():
    """View all uploaded files across all sessions"""
    all_uploads = Upload.query.join(UploadSession).filter(
        UploadSession.user_id == current_user.id
    ).order_by(Upload.uploaded_at.desc()).all()
    
    # Get directory stats
    total_size = sum(upload.file_size for upload in all_uploads)
    total_files = len(all_uploads)
    
    # Group by session
    sessions_data = {}
    for upload in all_uploads:
        session_id = upload.session.id
        if session_id not in sessions_data:
            sessions_data[session_id] = {
                'session': upload.session,
                'files': [],
                'total_size': 0
            }
        sessions_data[session_id]['files'].append(upload)
        sessions_data[session_id]['total_size'] += upload.file_size
    
    return render_template('files.html', 
                         sessions_data=sessions_data,
                         total_size=total_size,
                         total_files=total_files)


@app.route('/admin/upload/<int:upload_id>/delete', methods=['POST'])
@login_required
def delete_upload(upload_id):
    upload = Upload.query.get_or_404(upload_id)
    if upload.session.user_id != current_user.id:
        abort(403)
    
    if upload.upload_type == 'file' and upload.filename:
        filepath = os.path.join(app.config['UPLOAD_FOLDER'], upload.filename)
        if os.path.exists(filepath):
            os.remove(filepath)
        upload.session.current_size -= upload.file_size
    
    db.session.delete(upload)
    db.session.commit()
    
    return jsonify({'success': True})


@app.route('/<code>')
def upload_page(code):
    session = UploadSession.query.filter_by(short_code=code).first_or_404()
    
    valid, error = check_session_validity(session)
    
    # Check admin_only access
    if session.admin_only and not current_user.is_authenticated:
        flash('Admin access required. Please login.', 'error')
        return redirect(url_for('login', next=request.url))
    
    # Check if PIN is already verified in session
    pin_verified = verify_session_pin(session)
    
    return render_template('upload.html', session=session, valid=valid, error=error, pin_verified=pin_verified)


@app.route('/<code>/verify-pin', methods=['POST'])
def verify_pin_route(code):
    session = UploadSession.query.filter_by(short_code=code).first_or_404()
    
    data = request.get_json()
    pin = data.get('pin')
    
    if verify_session_pin(session, pin):
        return jsonify({'success': True, 'message': 'PIN verified'})
    else:
        return jsonify({'success': False, 'error': 'Invalid PIN'}), 403


@app.route('/<code>/upload', methods=['POST'])
def upload_file(code):
    session = UploadSession.query.filter_by(short_code=code).first_or_404()
    
    # Check admin_only access
    if session.admin_only and not current_user.is_authenticated:
        return jsonify({'success': False, 'error': 'Admin access required', 'redirect': url_for('login')}), 403
    
    # Check PIN with session storage
    pin = request.form.get('pin')
    if not verify_session_pin(session, pin):
        return jsonify({'success': False, 'error': 'Invalid PIN'}), 403
    
    valid, error = check_session_validity(session)
    if not valid:
        return jsonify({'success': False, 'error': error}), 400
    
    upload_type = request.form.get('type', 'file')
    
    if upload_type == 'file':
        if 'file' not in request.files:
            return jsonify({'success': False, 'error': 'No file provided'}), 400
        
        file = request.files['file']
        if file.filename == '':
            return jsonify({'success': False, 'error': 'No file selected'}), 400
        
        # Check file type restrictions
        if session.allowed_file_types and session.allowed_file_types != 'any':
            allowed_types = session.allowed_file_types.split(',')
            file_ext = file.filename.rsplit('.', 1)[1].lower() if '.' in file.filename else ''
            
            valid_extension = False
            for allowed_type in allowed_types:
                allowed_type = allowed_type.strip()
                if allowed_type == 'image' and file_ext in ['jpg', 'jpeg', 'png', 'gif', 'webp', 'svg', 'bmp']:
                    valid_extension = True
                    break
                elif allowed_type == 'video' and file_ext in ['mp4', 'avi', 'mov', 'mkv', 'webm', 'flv']:
                    valid_extension = True
                    break
                elif allowed_type == 'audio' and file_ext in ['mp3', 'wav', 'ogg', 'flac', 'm4a']:
                    valid_extension = True
                    break
                elif allowed_type == 'document' and file_ext in ['pdf', 'doc', 'docx', 'txt', 'rtf', 'odt', 'html', 'htm']:
                    valid_extension = True
                    break
                elif allowed_type == 'archive' and file_ext in ['zip', 'rar', '7z', 'tar', 'gz']:
                    valid_extension = True
                    break
            
            if not valid_extension:
                return jsonify({'success': False, 'error': f'File type not allowed. Allowed: {session.allowed_file_types}'}), 400
        
        # Check size limit
        file.seek(0, os.SEEK_END)
        file_size = file.tell()
        file.seek(0)
        
        if session.max_size_mb:
            max_size_bytes = session.max_size_mb * 1024 * 1024
            if session.current_size + file_size > max_size_bytes:
                return jsonify({'success': False, 'error': 'Size limit exceeded'}), 400
        
        # Save file
        original_filename = secure_filename(file.filename)
        filename = f"{secrets.token_hex(8)}_{original_filename}"
        filepath = os.path.join(app.config['UPLOAD_FOLDER'], filename)
        file.save(filepath)
        
        relative_path = sanitize_relative_path(request.form.get('relative_path'))
        upload = Upload(
            session_id=session.id,
            upload_type='file',
            filename=filename,
            original_filename=original_filename,
            file_size=file_size,
            content=relative_path
        )
        
        session.current_size += file_size
    
    elif upload_type == 'url':
        url = request.form.get('url')
        if not url:
            return jsonify({'success': False, 'error': 'No URL provided'}), 400
        
        upload = Upload(
            session_id=session.id,
            upload_type='url',
            content=url
        )
    
    elif upload_type == 'text':
        text = request.form.get('text')
        if not text:
            return jsonify({'success': False, 'error': 'No text provided'}), 400
        
        upload = Upload(
            session_id=session.id,
            upload_type='text',
            content=text
        )
    
    # Set file expiration
    expires_hours = request.form.get('expires_hours')
    if expires_hours:
        upload.expires_at = datetime.utcnow() + timedelta(hours=int(expires_hours))
    
    db.session.add(upload)
    db.session.commit()
    
    return jsonify({'success': True, 'upload_id': upload.id})


@app.route('/<code>/download/<int:upload_id>')
def download_file(code, upload_id):
    session = UploadSession.query.filter_by(short_code=code).first_or_404()
    upload = Upload.query.get_or_404(upload_id)
    
    if upload.session_id != session.id:
        abort(404)
    
    # Check admin_only access
    if session.admin_only and not current_user.is_authenticated:
        flash('Admin access required. Please login.', 'error')
        return redirect(url_for('login', next=request.url))
    
    # Check PIN with session storage
    if session.pin_code:
        if not verify_session_pin(session):
            abort(403)
    
    # Check expiration
    if upload.expires_at and datetime.utcnow() > upload.expires_at:
        abort(410)  # Gone
    
    session.download_count += 1
    
    # Check if max downloads reached after this download
    if session.max_downloads and session.download_count >= session.max_downloads:
        session.is_active = False
    
    db.session.commit()
    
    if upload.upload_type == 'file':
        filepath = os.path.join(app.config['UPLOAD_FOLDER'], upload.filename)
        if not os.path.exists(filepath):
            abort(404)
        return send_file(filepath, as_attachment=True, download_name=upload.original_filename)
    
    elif upload.upload_type == 'url':
        # For download, create a simple HTML file with redirect
        html_content = f'<html><head><meta http-equiv="refresh" content="0;url={upload.content}"></head><body>Redirecting to <a href="{upload.content}">{upload.content}</a></body></html>'
        return html_content, 200, {'Content-Type': 'text/html; charset=utf-8', 'Content-Disposition': 'attachment; filename="link.html"'}
    
    elif upload.upload_type == 'text':
        # For download, send as attachment
        return upload.content, 200, {'Content-Type': 'text/plain; charset=utf-8', 'Content-Disposition': 'attachment; filename="text.txt"'}


@app.route('/<code>/download-batch', methods=['POST'])
def download_batch(code):
    session = UploadSession.query.filter_by(short_code=code).first_or_404()

    if session.admin_only and not current_user.is_authenticated:
        return jsonify({'success': False, 'error': 'Admin access required'}), 403

    if session.pin_code and not verify_session_pin(session):
        return jsonify({'success': False, 'error': 'Invalid PIN'}), 403

    data = request.get_json(silent=True) or {}
    upload_ids = data.get('upload_ids', [])
    if not upload_ids:
        return jsonify({'success': False, 'error': 'No uploads selected'}), 400

    uploads = Upload.query.filter(Upload.id.in_(upload_ids), Upload.session_id == session.id).all()
    if not uploads:
        return jsonify({'success': False, 'error': 'No matching uploads found'}), 404

    now = datetime.utcnow()
    valid_uploads = [upload for upload in uploads if not upload.expires_at or upload.expires_at > now]
    if not valid_uploads:
        return jsonify({'success': False, 'error': 'Selected uploads have expired'}), 410

    download_increment = len(valid_uploads)
    if session.max_downloads and session.download_count + download_increment > session.max_downloads:
        return jsonify({'success': False, 'error': 'Maximum downloads limit reached'}), 400

    zip_buffer = BytesIO()
    with zipfile.ZipFile(zip_buffer, 'w', zipfile.ZIP_DEFLATED) as zip_file:
        for upload in valid_uploads:
            if upload.upload_type == 'file':
                filepath = os.path.join(app.config['UPLOAD_FOLDER'], upload.filename)
                if not os.path.exists(filepath):
                    continue
                archive_name = sanitize_relative_path(upload.content) or upload.original_filename
                zip_file.write(filepath, arcname=archive_name)
            elif upload.upload_type == 'url':
                url_content = f"{upload.content}\n"
                filename = f"link_{upload.id}.txt"
                zip_file.writestr(filename, url_content)
            elif upload.upload_type == 'text':
                filename = f"text_{upload.id}.txt"
                zip_file.writestr(filename, upload.content or '')

    session.download_count += download_increment
    if session.max_downloads and session.download_count >= session.max_downloads:
        session.is_active = False
    db.session.commit()

    zip_buffer.seek(0)
    return send_file(zip_buffer, as_attachment=True, download_name=f'{session.short_code}_uploads.zip', mimetype='application/zip')


@app.route('/<code>/view/<int:upload_id>')
def view_text(code, upload_id):
    session = UploadSession.query.filter_by(short_code=code).first_or_404()
    upload = Upload.query.get_or_404(upload_id)
    
    if upload.session_id != session.id:
        abort(404)
    
    # Check admin_only access
    if session.admin_only and not current_user.is_authenticated:
        flash('Admin access required. Please login.', 'error')
        return redirect(url_for('login', next=request.url))
    
    # Check PIN with session storage
    if session.pin_code:
        if not verify_session_pin(session):
            abort(403)
    
    # Check expiration
    if upload.expires_at and datetime.utcnow() > upload.expires_at:
        abort(410)  # Gone
    
    if upload.upload_type != 'text':
        abort(400)
    
    # Return text content for viewing in browser
    return upload.content, 200, {'Content-Type': 'text/plain; charset=utf-8'}


@app.route('/<code>/files/', defaults={'relative_path': ''}, endpoint='session_file_root')
@app.route('/<code>/files/<path:relative_path>', endpoint='session_file')
def session_file(code, relative_path):
    """Serve a stored file inline so HTML previews can load same-session assets."""
    session = UploadSession.query.filter_by(short_code=code).first_or_404()

    if session.admin_only and not current_user.is_authenticated:
        flash('Admin access required. Please login.', 'error')
        return redirect(url_for('login', next=request.url))

    if session.pin_code:
        if not verify_session_pin(session):
            abort(403)

    normalized_path = sanitize_relative_path(relative_path)
    if relative_path and not normalized_path:
        abort(404)

    upload = None
    if normalized_path:
        upload = Upload.query.filter_by(
            session_id=session.id,
            upload_type='file',
            content=normalized_path
        ).first()

        if not upload and '/' not in normalized_path:
            upload = Upload.query.filter_by(
                session_id=session.id,
                upload_type='file',
                original_filename=normalized_path
            ).first()

    if not upload:
        abort(404)

    filepath = os.path.join(app.config['UPLOAD_FOLDER'], upload.filename)
    if not os.path.exists(filepath):
        abort(404)

    mimetype, _ = mimetypes.guess_type(upload.original_filename)
    return send_file(filepath, as_attachment=False, download_name=upload.original_filename, mimetype=mimetype)


@app.route('/<code>/open/<int:upload_id>')
def open_html_file(code, upload_id):
    """Open an uploaded HTML file directly instead of inside the sandboxed preview page."""
    session = UploadSession.query.filter_by(short_code=code).first_or_404()
    upload = Upload.query.get_or_404(upload_id)

    if upload.session_id != session.id:
        abort(404)

    if session.admin_only and not current_user.is_authenticated:
        flash('Admin access required. Please login.', 'error')
        return redirect(url_for('login', next=request.url))

    if session.pin_code and not verify_session_pin(session):
        abort(403)

    if upload.expires_at and datetime.utcnow() > upload.expires_at:
        abort(410)

    if upload.upload_type != 'file':
        abort(400)

    if not is_html_file(upload.original_filename):
        abort(415)

    filepath = os.path.join(app.config['UPLOAD_FOLDER'], upload.filename)
    if not os.path.exists(filepath):
        abort(404)

    html_open_path = get_html_open_path(upload)
    if not html_open_path:
        abort(404)

    return redirect(url_for('session_file', code=session.short_code, relative_path=html_open_path))


@app.route('/<code>/preview/<int:upload_id>')
def preview_file(code, upload_id):
    session = UploadSession.query.filter_by(short_code=code).first_or_404()
    upload = Upload.query.get_or_404(upload_id)

    if upload.session_id != session.id:
        abort(404)

    if session.admin_only and not current_user.is_authenticated:
        flash('Admin access required. Please login.', 'error')
        return redirect(url_for('login', next=request.url))

    if session.pin_code and not verify_session_pin(session):
        abort(403)

    if upload.expires_at and datetime.utcnow() > upload.expires_at:
        abort(410)

    if upload.upload_type != 'file':
        abort(400)

    if not is_previewable_file(upload.original_filename):
        abort(415)

    filepath = os.path.join(app.config['UPLOAD_FOLDER'], upload.filename)
    if not os.path.exists(filepath):
        abort(404)

    if is_html_file(upload.original_filename):
        max_html_preview_bytes = 5 * 1024 * 1024
        if upload.file_size and upload.file_size > max_html_preview_bytes:
            abort(413)
        try:
            with open(filepath, 'r', encoding='utf-8') as html_file:
                html_content = html_file.read()
        except UnicodeDecodeError:
            abort(415)
        base_dir = sanitize_relative_path(posixpath.dirname(upload.content or '')) or ''
        resource_base_url = (
            url_for('session_file_root', code=session.short_code)
            if not base_dir
            else url_for('session_file', code=session.short_code, relative_path=f'{base_dir}/')
        )
        preview_html_content = inject_base_href(html_content, resource_base_url)
        return render_template(
            'html_preview.html',
            session=session,
            upload=upload,
            html_content=preview_html_content,
        )

    mimetype, _ = mimetypes.guess_type(upload.original_filename)
    return send_file(filepath, as_attachment=False, download_name=upload.original_filename, mimetype=mimetype)


@app.route('/<code>/qr')
def generate_qr(code):
    session = UploadSession.query.filter_by(short_code=code).first_or_404()
    
    url = url_for('upload_page', code=code, _external=True)
    
    qr = qrcode.QRCode(version=1, box_size=10, border=4)
    qr.add_data(url)
    qr.make(fit=True)
    
    img = qr.make_image(fill_color="black", back_color="white")
    
    img_io = BytesIO()
    img.save(img_io, 'PNG')
    img_io.seek(0)
    
    return send_file(img_io, mimetype='image/png')


@app.route('/api/session/<code>/info')
def session_info(code):
    session = UploadSession.query.filter_by(short_code=code).first_or_404()
    
    # Check admin_only access
    if session.admin_only and not current_user.is_authenticated:
        return jsonify({'error': 'Admin access required'}), 403
    
    uploads_data = []
    for upload in session.uploads:
        upload_data = {
            'id': upload.id,
            'type': upload.upload_type,
            'uploaded_at': upload.uploaded_at.isoformat(),
            'expires_at': upload.expires_at.isoformat() if upload.expires_at else None
        }
        
        if upload.upload_type == 'file':
            upload_data['filename'] = upload.original_filename
            upload_data['size'] = upload.file_size
        elif upload.upload_type in ['url', 'text']:
            upload_data['content'] = upload.content
        
        uploads_data.append(upload_data)
    
    return jsonify({
        'code': session.short_code,
        'name': session.custom_name,
        'created_at': session.created_at.isoformat(),
        'expires_at': session.expires_at.isoformat() if session.expires_at else None,
        'is_active': session.is_active,
        'has_pin': bool(session.pin_code),
        'stats': {
            'files_count': len(session.uploads),
            'max_files': session.max_files,
            'current_size_mb': round(session.current_size / 1024 / 1024, 2),
            'max_size_mb': session.max_size_mb,
            'download_count': session.download_count,
            'max_downloads': session.max_downloads
        },
        'uploads': uploads_data
    })


# Error handlers
@app.errorhandler(404)
def page_not_found(e):
    return render_template('404.html'), 404


if __name__ == '__main__':
    # For local development only
    from init_db import init_db
    init_db()
    app.run(port=3000, host='0.0.0.0')
